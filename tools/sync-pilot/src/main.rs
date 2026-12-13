//! One fixed synthetic document. No input path to any existing Dashtext library.
use std::env;
use std::fs::File;
use std::fs::{
    self,
};
use std::io::Write;
use std::net::TcpListener;
use std::path::Path;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use automerge::ActorId;
use automerge::AutoCommit;
use automerge::Change;
use automerge::ObjType;
use automerge::ROOT;
use automerge::ReadDoc;
use automerge::transaction::Transactable;
use rusqlite::Connection;
use tailnet_sync::Policy;
use tailnet_sync::Session;
use tailnet_sync::discover;
const APP: &str = "dashtext-pilot/1";
const PORT: u16 = 49372;

fn update(dir: &Path, f: impl FnOnce(&mut Policy) -> Result<()>) -> Result<()> {
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("policy.lock"))?;
    lock.lock()?;
    let path = dir.join("policy.json");
    let mut p = Policy::load(&path)?;
    f(&mut p)?;
    p.save(&path)
}

// Both peers start at one common change and independently edit opposite ends.
fn fixture(server: bool) -> Result<(AutoCommit, Vec<u8>)> {
    let mut doc = AutoCommit::new().with_actor(ActorId::from([1; 16]));
    let body = doc.put_object(ROOT, "body", ObjType::Text)?;
    doc.splice_text(&body, 0, 0, "draft")?;
    let base = doc.get_heads();
    doc.set_actor(ActorId::from([if server { 2 } else { 3 }; 16]));
    if server {
        doc.splice_text(&body, 0, 0, "offline ")?;
    } else {
        doc.splice_text(&body, 5, 0, " edit")?;
    }
    let bytes = doc.get_changes(&base)[0].raw_bytes().to_vec();
    Ok((doc, bytes))
}

fn exchange(dir: &Path, mut session: Session, server: bool, drop_first: bool) -> Result<()> {
    let (mut local, delta) = fixture(server)?;
    let expected = fixture(!server)?.1;
    let mut db = Connection::open(dir.join(if server { "server.db" } else { "client.db" }))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS pilot(id INTEGER PRIMARY KEY, state BLOB NOT NULL)",
    )?;
    db.execute("INSERT OR IGNORE INTO pilot VALUES(1,?1)", [local.save()])?;
    if drop_first {
        return Ok(());
    }
    session.send(&delta)?;
    let incoming = session.receive()?;
    // This pilot deliberately accepts only the exact synthetic counterpart.
    ensure!(incoming == expected, "unexpected synthetic change");
    let tx = db.transaction()?;
    let bytes: Vec<u8> = tx.query_row("SELECT state FROM pilot WHERE id=1", [], |r| r.get(0))?;
    let mut doc = AutoCommit::load(&bytes)?;
    doc.apply_changes([Change::from_bytes(incoming)?])?;
    let body = doc.get(ROOT, "body")?.context("missing text")?.1;
    ensure!(
        doc.text(body)? == "offline draft edit" && doc.get_changes(&[]).len() == 3,
        "merge failed"
    );
    let heads = serde_json::to_vec(&doc.get_heads())?;
    tx.execute("UPDATE pilot SET state=?1 WHERE id=1", [doc.save()])?;
    session.check()?;
    tx.commit()?;
    session.send(&heads)?;
    ensure!(heads == session.receive()?, "different heads");
    let id = session.peer().id.clone();
    let scope = session.tailnet();
    update(dir, |p| {
        ensure!(p.allows(scope, &id), "sync paused");
        p.last_sync
            .insert(id, SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs());
        Ok(())
    })?;
    println!("Merged synthetic edits, verified matching heads and three changes.");
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let cmd = args
        .first()
        .context("status | on | off | exclude ID | allow ID | listen | sync NAME | interrupt NAME")?
        .as_str();
    let dir = env::var_os("DASHTEXT_PILOT_DIR")
        .context("set DASHTEXT_PILOT_DIR to a private disposable directory")?;
    let dir = Path::new(&dir);
    fs::create_dir_all(dir)?;
    let path = dir.join("policy.json");
    let arg = || args.get(1).context("missing device");
    if matches!(cmd, "off" | "on" | "exclude" | "allow") {
        return update(dir, |p| {
            match cmd {
                "on" => p.enabled = true,
                "off" => p.enabled = false,
                "exclude" => {
                    p.excluded.insert(arg()?.clone());
                }
                _ => {
                    p.excluded.remove(arg()?);
                }
            }
            Ok(())
        });
    }
    let p = Policy::load(&path)?;
    if cmd == "status" {
        let mut output = String::new();
        output.push_str(if p.enabled { "Sync on\n" } else { "Sync off\n" });
        if let Ok(n) = discover() {
            if p.tailnet.as_ref().is_some_and(|t| t != &n.tailnet) {
                output.push_str("Paused: tailnet changed\n");
            } else {
                for peer in n.peers {
                    let state = if p.excluded.contains(&peer.id) {
                        "excluded"
                    } else if peer.online {
                        "online"
                    } else {
                        "offline"
                    };
                    let last = p
                        .last_sync
                        .get(&peer.id)
                        .map_or_else(|| "never".to_owned(), |t| format!("Unix {t}"));
                    output.push_str(&format!(
                        "{} {} {state}, last sync: {last}\n",
                        peer.name, peer.id
                    ));
                }
            }
        } else {
            output.push_str("Tailscale unavailable\n");
        }
        if let Err(e) = std::io::stdout().write_all(output.as_bytes())
            && e.kind() != std::io::ErrorKind::BrokenPipe
        {
            return Err(e.into());
        }
        return Ok(());
    }
    ensure!(
        matches!(cmd, "listen" | "sync" | "interrupt"),
        "unknown command"
    );
    ensure!(p.enabled, "sync off");
    let net = discover()?;
    update(dir, |p| p.pin(&net.tailnet))?;
    if cmd == "listen" {
        let listener = TcpListener::bind((net.me.ip, PORT))?;
        println!("Waiting for one synthetic exchange.");
        let session = Session::accept(listener.accept()?.0, &net, APP, &path)?;
        exchange(dir, session, true, false)
    } else {
        let name = arg()?;
        let peers: Vec<_> = net
            .peers
            .iter()
            .filter(|p| p.name == *name || p.id == *name)
            .collect();
        let [peer] = peers.as_slice() else {
            bail!("unknown or ambiguous device")
        };
        exchange(
            dir,
            Session::connect(&net, peer, PORT, APP, &path)?,
            false,
            cmd == "interrupt",
        )
    }
}

#[test]
fn reproducible_deltas() -> Result<()> {
    for server in [true, false] {
        let (mut doc, delta) = fixture(server)?;
        assert_eq!(fixture(server)?.1, delta);
        let other = Change::from_bytes(fixture(!server)?.1)?;
        doc.apply_changes([other.clone(), other])?;
        assert_eq!(doc.get_changes(&[]).len(), 3);
    }
    Ok(())
}
