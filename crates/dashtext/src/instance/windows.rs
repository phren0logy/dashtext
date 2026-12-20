//! One local, single-owner pipe per library. A launch carries a command and optional
//! review text. The OS releases the name when the last handle closes.
use std::io::ErrorKind;
use std::time::Duration;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use sha2::Digest as _;
use sha2::Sha256;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::windows::named_pipe::ClientOptions;
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::net::windows::named_pipe::ServerOptions;
use tokio::runtime::Builder;
use tokio::runtime::Runtime;
use tokio::time::timeout;

use super::Claim;
use super::Request;
use crate::paths::Paths;

const TIMEOUT: Duration = Duration::from_secs(2);
const ERROR_PIPE_BUSY: i32 = 231;

fn pipe_name(paths: &Paths) -> String {
    let hash = Sha256::digest(paths.library().as_os_str().as_encoded_bytes());
    format!(r"\\.\pipe\dashtext-{hash:x}")
}

fn runtime() -> std::io::Result<Runtime> {
    Builder::new_current_thread().enable_all().build()
}

pub struct Listener {
    runtime: Runtime,
    pipe: NamedPipeServer,
    name: String,
}

pub fn claim(paths: &Paths, request: &Request) -> Result<Claim> {
    let name = pipe_name(paths);
    let runtime = runtime()?;
    let result = {
        let _enter = runtime.enter();
        ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&name)
    };
    match result {
        Ok(pipe) => Ok(Claim::Primary(Listener {
            runtime,
            pipe,
            name,
        })),
        Err(e)
            if e.kind() == ErrorKind::PermissionDenied
                || e.raw_os_error() == Some(ERROR_PIPE_BUSY) =>
        {
            runtime
                .block_on(send(&name, request))
                .context("could not reach the running Dashtext instance")?;
            Ok(Claim::Forwarded)
        }
        Err(e) => Err(e).context("could not create the Dashtext instance pipe"),
    }
}

pub fn notify(paths: &Paths, request: Request) {
    let name = pipe_name(paths);
    let task = async move {
        if let Err(e) = send(&name, &request).await {
            log::debug!("no running instance to notify: {e}");
        }
    };
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        drop(handle.spawn(task));
    } else if let Ok(rt) = runtime() {
        rt.block_on(task);
    }
}

async fn send(name: &str, request: &Request) -> Result<()> {
    timeout(TIMEOUT, async {
        let mut pipe = loop {
            match ClientOptions::new().open(name) {
                Ok(pipe) => break pipe,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(e) => return Err(e.into()),
            }
        };
        let message = request.to_string();
        pipe.write_u8(u8::try_from(message.len())?).await?;
        pipe.write_all(message.as_bytes()).await?;
        if let Request::Review { text, .. } | Request::Markdown(text) = request {
            pipe.write_all(text.as_bytes()).await?;
        }
        let mut reply = [0; 2];
        pipe.read_exact(&mut reply).await?;
        ensure!(&reply == b"ok", "instance rejected request");
        Ok(())
    })
    .await?
}

async fn receive(
    pipe: &mut NamedPipeServer,
    requests: &async_channel::Sender<Request>,
) -> Result<()> {
    let mut message = [0; 64];
    let len = usize::from(pipe.read_u8().await?);
    let bytes = message.get_mut(..len).context("invalid request length")?;
    pipe.read_exact(bytes).await?;
    let header = std::str::from_utf8(bytes)?;
    let mut body = vec![0; super::body_size(header)?];
    pipe.read_exact(&mut body).await?;
    let request = super::decode(header, body)?;
    ensure!(requests.try_send(request).is_ok(), "instance busy");
    pipe.write_all(b"ok").await?;
    // DisconnectNamedPipe discards unread bytes. Wait for the client to
    // consume the acknowledgement and drop its handle before reusing it.
    let _closed = pipe.read_u8().await;
    Ok(())
}

pub struct SocketGuard {
    stop: async_channel::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        self.stop.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Listener {
    pub fn serve(self, requests: async_channel::Sender<Request>) -> Result<SocketGuard> {
        let (stop, stopped) = async_channel::bounded(1);
        let Self {
            runtime,
            mut pipe,
            name,
        } = self;
        let thread = std::thread::Builder::new()
            .name("dashtext-instance".into())
            .spawn(move || {
                runtime.block_on(async {
                    loop {
                        tokio::select! {
                            _ = stopped.recv() => break,
                            result = pipe.connect() => {
                                if let Err(e) = result {
                                    log::warn!("instance pipe failed: {e}");
                                    break;
                                }
                            }
                        }
                        // Keep ownership continuously, but never reuse a stream
                        // with pending reads or a buffered EOF from the last client.
                        let next = ServerOptions::new()
                            .reject_remote_clients(true)
                            .create(&name);
                        let _ = timeout(TIMEOUT, receive(&mut pipe, &requests)).await;
                        match next {
                            Ok(next) => pipe = next,
                            Err(e) => {
                                log::warn!("instance pipe replacement failed: {e}");
                                break;
                            }
                        }
                    }
                });
            })?;
        Ok(SocketGuard {
            stop,
            thread: Some(thread),
        })
    }
}
