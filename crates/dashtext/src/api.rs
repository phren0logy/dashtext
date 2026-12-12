//! Opt-in, write-only ingestion. Running the desktop never starts a listener.
mod payload;
mod server;

use anyhow::ensure;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use dashtext_core::Store;
use sha2::Digest as _;
use sha2::Sha256;

use crate::paths::Paths;

#[derive(clap::Subcommand, Debug)]
pub enum Command {
    /// Start the foreground capture service on IPv4 loopback only.
    Serve {
        #[arg(long, default_value_t = 38471)]
        port: u16,
    },
    /// Print a new write-only bearer token once.
    Create { label: String },
    /// List client IDs, labels, capture counts and last activity.
    List,
    /// Show the last 25 captures without draft content.
    Recent,
    /// Revoke a client by its numeric ID, preserving its drafts.
    Revoke { id: i64 },
}

pub fn create_token(store: &Store, label: &str) -> anyhow::Result<String> {
    let label = label.trim();
    ensure!(
        !label.is_empty() && label.len() <= 128 && !label.chars().any(char::is_control),
        "Choose a short client name."
    );
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|err| anyhow::anyhow!("could not generate token ({err})"))?;
    let token = format!("dt_{}", URL_SAFE_NO_PAD.encode(bytes));
    store.add_client(label, &Sha256::digest(token.as_bytes()).into())?;
    Ok(token)
}

impl Command {
    pub fn execute(self, paths: &Paths) -> anyhow::Result<()> {
        let store = Store::open(&paths.library())?;
        match self {
            Self::Serve { port } => server::serve(store, paths.clone(), port)?,
            Self::Create { label } => println!("{}", create_token(&store, &label)?),
            Self::List => {
                for client in store.capture_clients()? {
                    let last = client
                        .last_seen
                        .and_then(|t| chrono::DateTime::from_timestamp_millis(t.as_millis()))
                        .map_or_else(|| "never".into(), |date| date.to_rfc3339());
                    println!(
                        "{}\t{}\t{}\t{last}",
                        client.id, client.label, client.captures
                    );
                }
            }
            Self::Recent => {
                for event in store.recent_captures()? {
                    let time =
                        chrono::DateTime::from_timestamp_millis(event.received_at.as_millis())
                            .map_or_else(|| "unknown".into(), |t| t.to_rfc3339());
                    println!("{time}\t{}\t{}", event.client, event.draft_id);
                }
            }
            Self::Revoke { id } => ensure!(store.revoke_client(id)?, "No client with ID {id}"),
        }
        Ok(())
    }
}
