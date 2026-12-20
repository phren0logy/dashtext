//! Single-instance coordination.
//!
//! The first Dashtext process listens on a local named pipe on Windows and a Unix
//! socket on other desktops. Later invocations (`dashtext`, `dashtext capture`, or a desktop
//! shortcut bound to them) connect, hand over their request and exit, so the
//! capture window opens in the already running app within milliseconds.
//!
//! Each connection carries one request, newline-delimited on Unix or length-prefixed
//! on Windows. A review header is followed by exactly the stated number
//! of UTF-8 bytes. The `ok` reply confirms enqueueing, never a save.

use std::fmt;
use std::str::FromStr;

/// Something a process asks the primary instance to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Show the drafts window.
    Open,
    Markdown(String),
    Draft(dashtext_core::DraftId),
    /// Show the inbox even if the drafts window is in another scope.
    Inbox,
    /// Show the quick capture window.
    Capture,
    Review {
        text: String,
        ai: bool,
    },
    Clipboard {
        ai: bool,
    },
    Scratchpad,
    /// The library changed on disk; refresh what is shown.
    Reload,
}

impl fmt::Display for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Draft(id) => return write!(f, "draft {id}"),
            Self::Open => "open",
            Self::Markdown(path) => return write!(f, "markdown {}", path.len()),
            Self::Inbox => "inbox",
            Self::Capture => "capture",
            Self::Review { text, ai } => {
                let name = if *ai { "assist" } else { "review" };
                return write!(f, "{name} {}", text.len());
            }
            Self::Clipboard { ai: true } => "assist-clipboard",
            Self::Clipboard { ai: false } => "review-clipboard",
            Self::Scratchpad => "scratchpad",
            Self::Reload => "reload",
        })
    }
}

impl FromStr for Request {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "open" => Ok(Self::Open),
            "inbox" => Ok(Self::Inbox),
            "capture" => Ok(Self::Capture),
            "assist-clipboard" => Ok(Self::Clipboard { ai: true }),
            "review-clipboard" => Ok(Self::Clipboard { ai: false }),
            "scratchpad" => Ok(Self::Scratchpad),
            "reload" => Ok(Self::Reload),
            line if line.starts_with("draft ") => line
                .trim_start_matches("draft ")
                .parse()
                .map(Self::Draft)
                .map_err(|_error| "invalid draft ID".to_owned()),
            _ => Err("unknown instance request".to_owned()),
        }
    }
}

const MAX_REVIEW: usize = 1024 * 1024;

impl Request {
    pub fn read_review(input: impl std::io::Read, ai: bool) -> anyhow::Result<Self> {
        use std::io::Read as _;
        let mut bytes = Vec::new();
        input.take(MAX_REVIEW as u64 + 1).read_to_end(&mut bytes)?;
        Self::review(bytes, ai)
    }

    fn review(bytes: Vec<u8>, ai: bool) -> anyhow::Result<Self> {
        anyhow::ensure!(bytes.len() <= MAX_REVIEW, "capture exceeds 1 MiB");
        let text = String::from_utf8(bytes)?;
        anyhow::ensure!(
            !text.contains('\0') && !text.trim().is_empty(),
            "provide nonempty UTF-8 text without NUL bytes"
        );
        Ok(Self::Review { text, ai })
    }
}

/// Bound allocation before reading a body. Existing commands have no body.
fn body_size(header: &str) -> anyhow::Result<usize> {
    if let Some(size) = header.strip_prefix("markdown ") {
        let n = size.parse()?;
        anyhow::ensure!((1..=32768).contains(&n), "invalid path length");
        return Ok(n);
    }
    let Some(size) = header
        .strip_prefix("review ")
        .or_else(|| header.strip_prefix("assist "))
    else {
        return Ok(0);
    };
    let len = size.parse()?;
    anyhow::ensure!((1..=MAX_REVIEW).contains(&len), "invalid capture length");
    Ok(len)
}

fn decode(header: &str, bytes: Vec<u8>) -> anyhow::Result<Request> {
    if header.starts_with("markdown ") {
        let path = String::from_utf8(bytes)?;
        anyhow::ensure!(
            std::path::Path::new(&path).is_absolute() && !path.contains('\0'),
            "expected absolute path"
        );
        Ok(Request::Markdown(path))
    } else if bytes.is_empty() {
        header.parse().map_err(anyhow::Error::msg)
    } else {
        Request::review(bytes, header.starts_with("assist "))
    }
}

/// The outcome of trying to become the primary instance.
pub enum Claim {
    /// This process is the primary instance; serve requests with the listener.
    Primary(Listener),
    /// Another instance is running and accepted the request.
    Forwarded,
}

impl Claim {
    #[cfg(test)]
    fn into_primary(self) -> Option<Listener> {
        match self {
            Self::Primary(listener) => Some(listener),
            Self::Forwarded => None,
        }
    }
}

pub use platform::Listener;
pub use platform::claim;
pub use platform::notify;

#[cfg(unix)]
mod platform {
    use std::io::BufRead as _;
    use std::io::BufReader;
    use std::io::ErrorKind;
    use std::io::Read as _;
    use std::io::Write as _;
    use std::os::unix::fs::FileTypeExt as _;
    use std::os::unix::net::UnixListener;
    use std::os::unix::net::UnixStream;
    use std::path::Path;
    use std::path::PathBuf;
    use std::time::Duration;

    use anyhow::Context as _;

    use super::Claim;
    use super::Request;
    use crate::paths::Paths;

    const TIMEOUT: Duration = Duration::from_secs(2);

    pub struct Listener {
        listener: UnixListener,
        path: PathBuf,
    }

    /// Becomes the primary instance, or forwards `request` to the running one.
    pub fn claim(paths: &Paths, request: &Request) -> anyhow::Result<Claim> {
        let path = paths.socket();
        // Serialize bind through stale-socket recovery. Two shortcuts arriving
        // together must not unlink each other's newly bound listener. Keep the
        // lock file in place so every launcher locks the same inode.
        let lock = std::fs::File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path.with_extension("lock"))
            .context("could not open the instance lock")?;
        lock.lock().context("could not lock the instance socket")?;
        match UnixListener::bind(&path) {
            Ok(listener) => Ok(Claim::Primary(Listener { listener, path })),
            Err(error) if error.kind() == ErrorKind::AddrInUse => {
                match UnixStream::connect(&path) {
                    Ok(stream) => {
                        drop(lock);
                        // Someone is listening. If it is slow to answer, it
                        // is still alive: report that rather than taking
                        // over its socket.
                        exchange(stream, request).with_context(|| {
                            format!(
                                "Dashtext is running but did not answer on {}",
                                path.display()
                            )
                        })?;
                        return Ok(Claim::Forwarded);
                    }
                    // The previous instance can unlink its socket during quit.
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) if error.kind() == ErrorKind::ConnectionRefused => {
                        anyhow::ensure!(
                            path.symlink_metadata()?.file_type().is_socket(),
                            "expected an instance socket at {}",
                            path.display()
                        );
                        std::fs::remove_file(&path).with_context(|| {
                            format!("could not remove stale socket {}", path.display())
                        })?;
                    }
                    Err(error) => {
                        return Err(error)
                            .with_context(|| format!("could not connect to {}", path.display()));
                    }
                }
                let listener = UnixListener::bind(&path)
                    .with_context(|| format!("could not listen on {}", path.display()))?;
                Ok(Claim::Primary(Listener { listener, path }))
            }
            Err(error) => {
                Err(error).with_context(|| format!("could not listen on {}", path.display()))
            }
        }
    }

    /// Sends `request` to a running instance, if there is one.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "Windows moves the same request into a task"
    )]
    pub fn notify(paths: &Paths, request: Request) {
        // Failing to reach an instance only means none is running.
        if let Err(error) = send(&paths.socket(), &request) {
            log::debug!("no running instance to notify: {error}");
        }
    }

    fn send(path: &Path, request: &Request) -> std::io::Result<()> {
        exchange(UnixStream::connect(path)?, request)
    }

    fn exchange(mut stream: UnixStream, request: &Request) -> std::io::Result<()> {
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        writeln!(stream, "{request}")?;
        if let Request::Review { text, .. } | Request::Markdown(text) = request {
            stream.write_all(text.as_bytes())?;
        }

        let mut reply = String::new();
        BufReader::new(stream).take(16).read_line(&mut reply)?;
        if reply.trim() == "ok" {
            Ok(())
        } else {
            Err(std::io::Error::other(format!(
                "unexpected reply `{}`",
                reply.trim()
            )))
        }
    }

    impl Listener {
        /// Accepts requests on a background thread and delivers them to
        /// `requests` until the receiving side is dropped. Keep the returned
        /// guard until the app quits; dropping it removes the socket.
        pub fn serve(
            self,
            requests: async_channel::Sender<Request>,
        ) -> anyhow::Result<SocketGuard> {
            let guard = SocketGuard {
                path: self.path.clone(),
            };
            let listener = self.listener;
            std::thread::Builder::new()
                .name("dashtext-instance".into())
                .spawn(move || {
                    for stream in listener.incoming() {
                        let mut stream = match stream {
                            Ok(stream) => stream,
                            Err(error) => {
                                log::warn!("instance socket accept failed: {error}");
                                continue;
                            }
                        };
                        match receive(&stream) {
                            Ok(request) => {
                                if requests.try_send(request).is_ok() {
                                    _ = stream.write_all(b"ok\n");
                                } else if requests.is_closed() {
                                    break;
                                }
                            }
                            Err(error) => log::warn!("ignored instance request: {error}"),
                        }
                    }
                })
                .context("could not start the instance listener")?;
            Ok(guard)
        }
    }

    /// Removes the instance socket when dropped.
    pub struct SocketGuard {
        path: PathBuf,
    }

    fn receive(stream: &UnixStream) -> anyhow::Result<Request> {
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let mut line = String::new();
        let mut reader = BufReader::new(stream);
        reader.by_ref().take(65).read_line(&mut line)?;
        let header = line.strip_suffix('\n').context("invalid request header")?;
        let mut body = vec![0; super::body_size(header)?];
        reader.read_exact(&mut body)?;
        super::decode(header, body)
    }

    impl Drop for SocketGuard {
        fn drop(&mut self) {
            // Best effort: a leftover socket is detected as stale next launch.
            if let Err(error) = std::fs::remove_file(&self.path) {
                log::debug!("could not remove {}: {error}", self.path.display());
            }
        }
    }
}

#[cfg(windows)]
#[path = "instance/windows.rs"]
mod platform;

#[cfg(not(any(unix, windows)))]
mod platform {
    use super::Claim;
    use super::Request;
    use crate::paths::Paths;

    /// Without Unix sockets every process is its own instance.
    pub struct Listener;

    pub struct SocketGuard;

    pub fn claim(_: &Paths, _: &Request) -> anyhow::Result<Claim> {
        Ok(Claim::Primary(Listener))
    }

    pub fn notify(_: &Paths, _: Request) {}

    impl Listener {
        pub fn serve(self, _: async_channel::Sender<Request>) -> anyhow::Result<SocketGuard> {
            Ok(SocketGuard)
        }
    }
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    #[cfg(unix)]
    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::paths::Paths;

    fn paths(dir: &tempfile::TempDir) -> Paths {
        Paths::in_dir(dir.path())
    }

    #[cfg(unix)]
    #[test]
    fn a_leftover_socket_is_taken_over() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let paths = paths(&dir);
        // Bound and closed without unlinking, as after a crash.
        drop(UnixListener::bind(paths.socket()).expect("bind"));

        assert!(matches!(
            claim(&paths, &Request::Open),
            Ok(Claim::Primary(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_regular_file_is_never_treated_as_a_stale_socket() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let paths = paths(&dir);
        std::fs::write(paths.socket(), b"keep").expect("fixture");
        assert!(claim(&paths, &Request::Capture).is_err());
        assert_eq!(std::fs::read(paths.socket()).expect("original"), b"keep");
    }

    #[cfg(unix)]
    #[test]
    fn simultaneous_shortcuts_recover_one_primary_after_a_crash() {
        const COUNT: usize = 8;
        let dir = tempfile::tempdir().expect("create temp dir");
        let paths = paths(&dir);
        drop(UnixListener::bind(paths.socket()).expect("stale socket"));
        let start = std::sync::Barrier::new(COUNT);
        let (sender, requests) = async_channel::bounded(COUNT);
        let guards = std::thread::scope(|scope| {
            let workers = (0..COUNT)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        claim(&paths, &Request::Capture)
                            .expect("launch")
                            .into_primary()
                            .map(|listener| listener.serve(sender.clone()).expect("serve"))
                    })
                })
                .collect::<Vec<_>>();
            workers
                .into_iter()
                .filter_map(|worker| worker.join().expect("launcher"))
                .collect::<Vec<_>>()
        });
        assert_eq!(guards.len(), 1);
        assert!(matches!(
            claim(&paths, &Request::Inbox),
            Ok(Claim::Forwarded)
        ));
        for _ in 1..COUNT {
            assert_eq!(requests.try_recv(), Ok(Request::Capture));
        }
        assert_eq!(requests.try_recv(), Ok(Request::Inbox));
    }

    #[cfg(unix)]
    #[test]
    fn a_slow_instance_keeps_its_socket() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let paths = paths(&dir);
        // Listening but not yet answering, like an instance still starting up.
        let _busy = UnixListener::bind(paths.socket()).expect("bind");

        assert!(claim(&paths, &Request::Capture).is_err());
        assert!(
            paths.socket().exists(),
            "the running instance keeps its socket"
        );
    }

    #[cfg(unix)]
    #[test]
    fn broken_review_frames_do_not_reach_the_app_or_block_the_next_request() {
        use std::io::Write as _;
        use std::os::unix::net::UnixStream;

        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths(&dir);
        let listener = claim(&paths, &Request::Open)
            .expect("claim")
            .into_primary()
            .expect("primary");
        let (sender, requests) = async_channel::bounded(1);
        let _guard = listener.serve(sender).expect("serve");
        for frame in [
            b"review 6\nshort".as_slice(),
            b"review 1\n\xff",
            b"review 1048577\n",
            b"capture",
        ] {
            UnixStream::connect(paths.socket())
                .expect("connect")
                .write_all(frame)
                .expect("frame");
        }
        assert!(matches!(
            claim(&paths, &Request::Inbox),
            Ok(Claim::Forwarded)
        ));
        assert_eq!(requests.try_recv(), Ok(Request::Inbox));
    }

    #[test]
    fn requests_reach_the_primary_instance() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let paths = paths(&dir);
        let listener = claim(&paths, &Request::Open)
            .expect("claim the socket")
            .into_primary()
            .expect("the first claim becomes primary");
        let (sender, requests) = async_channel::unbounded();
        let _guard = listener.serve(sender).expect("serve");

        assert!(matches!(
            claim(&paths, &Request::Capture),
            Ok(Claim::Forwarded)
        ));
        assert_eq!(requests.recv_blocking(), Ok(Request::Capture));
    }

    #[test]
    fn review_forwards_bounded_multiline_utf8_without_putting_text_in_the_header() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths(&dir);
        let listener = claim(&paths, &Request::Open)
            .expect("claim")
            .into_primary()
            .expect("primary");
        let (sender, requests) = async_channel::bounded(1);
        let _guard = listener.serve(sender).expect("serve");
        let mut text = "  café\r\ninbox\n".to_owned();
        text.push_str(&" ".repeat(MAX_REVIEW - text.len()));
        let file = Request::Markdown(
            dir.path()
                .join("Café note.md")
                .to_string_lossy()
                .into_owned(),
        );
        assert!(matches!(claim(&paths, &file), Ok(Claim::Forwarded)));
        assert_eq!(requests.recv_blocking(), Ok(file));
        assert!(body_size("markdown 32769").is_err());
        assert!(decode("markdown 4", b"x.md".to_vec()).is_err());
        for (ai, header) in [(false, "review"), (true, "assist")] {
            let request = Request::read_review(text.as_bytes(), ai).expect("maximum review");
            assert_eq!(request.to_string(), format!("{header} {MAX_REVIEW}"));
            assert!(matches!(claim(&paths, &request), Ok(Claim::Forwarded)));
            assert_eq!(requests.recv_blocking(), Ok(request));
        }
    }

    #[test]
    fn review_rejects_non_text_and_unbounded_sizes() {
        for input in [
            b" ".as_slice(),
            b"",
            b"a\0b",
            b"\xff",
            &vec![b'x'; MAX_REVIEW + 1],
        ] {
            assert!(Request::read_review(input, false).is_err());
        }
        for header in [
            "review 0",
            "review invalid",
            "review 1048577",
            "assist 0",
            "assist 1048577",
        ] {
            assert!(body_size(header).is_err());
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_reuses_the_pipe_and_releases_it_on_exit() {
        let dir = tempfile::tempdir().expect("test directory");
        let paths = paths(&dir);
        let listener = claim(&paths, &Request::Open)
            .expect("claim")
            .into_primary()
            .expect("primary");
        let (sender, requests) = async_channel::unbounded();
        let guard = listener.serve(sender).expect("serve");
        for request in [
            Request::Inbox,
            Request::Capture,
            Request::Scratchpad,
            Request::Draft(dashtext_core::DraftId::default()),
        ] {
            let result = claim(&paths, &request).expect("forward request");
            assert!(matches!(result, Claim::Forwarded), "{request:?}");
            assert_eq!(requests.try_recv(), Ok(request));
        }
        notify(&paths, Request::Reload);
        assert_eq!(requests.try_recv(), Ok(Request::Reload));
        drop(guard);
        assert!(matches!(
            claim(&paths, &Request::Open),
            Ok(Claim::Primary(_))
        ));
    }

    #[test]
    fn requests_round_trip_through_text() {
        for request in [
            Request::Open,
            Request::Inbox,
            Request::Capture,
            Request::Clipboard { ai: true },
            Request::Clipboard { ai: false },
            Request::Reload,
            Request::Scratchpad,
            Request::Draft(dashtext_core::DraftId::default()),
        ] {
            assert_eq!(request.to_string().parse(), Ok(request));
        }
        assert!("launch".parse::<Request>().is_err());
    }
}
