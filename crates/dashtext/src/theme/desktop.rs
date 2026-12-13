//! Omarchy's shell font scale and Hyprland's effective control radii.
use std::fs;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::Duration;

use directories::BaseDirs;
use gpui_kit::App;
use gpui_kit::Global;
use gpui_kit::Pixels;
use gpui_kit::component::Theme;
use gpui_kit::px;

use super::omarchy::SystemThemes;

// The shell also accepts bare words and unquoted width lists, so a generic
// TOML parser can reject valid themes. Read only the shell's [font] section.
fn base_size(source: &str) -> Option<u16> {
    let mut font = false;
    let mut size = None;
    for line in source.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.starts_with('[') {
            font = line == "[font]";
        } else if font
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "base-size"
        {
            let value = value.trim();
            let raw = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(value);
            if let Ok(n) = raw.parse::<u16>()
                && n > 0
            {
                size = Some(n);
            }
        }
    }
    size
}

pub(super) fn scale(user: &Path, theme: &Path) -> f32 {
    let size = [user, theme]
        .into_iter()
        .find_map(|path| base_size(&fs::read_to_string(path).ok()?))
        .unwrap_or(12);
    f32::from(size) / 12.
}

// Theme configs omit some fields, so removing one does not reset them.
// Keep unscaled originals to avoid compounding the scale on each reload.
#[derive(Clone, Copy)]
pub(super) struct Metrics {
    font: Pixels,
    mono: Pixels,
    radius: Pixels,
    large: Pixels,
}

impl Metrics {
    pub(super) fn capture(theme: &Theme) -> Self {
        Self {
            font: theme.font_size,
            mono: theme.mono_font_size,
            radius: theme.radius,
            large: theme.radius_lg,
        }
    }

    pub(super) fn restore(self, theme: &mut Theme) {
        theme.font_size = self.font;
        theme.mono_font_size = self.mono;
        theme.radius = self.radius;
        theme.radius_lg = self.large;
    }

    pub(super) fn apply(self, theme: &mut Theme, scale: f32, radius: Radius) {
        theme.font_size = self.font * scale;
        theme.mono_font_size = self.mono * scale;
        radius.apply(theme);
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Radius(u16);
impl Global for Radius {}

impl Radius {
    fn apply(self, theme: &mut Theme) {
        theme.radius = px(f32::from(self.0.min(4)));
        theme.radius_lg = px(f32::from(self.0));
    }

    pub(super) fn current(cx: &mut App) -> Self {
        if let Some(value) = cx.try_global::<Self>() {
            return *value;
        }
        cx.set_global(Self::default());
        if let Some(home) = BaseDirs::new()
            && let Some(runtime) = home.runtime_dir()
            && let Some(signature) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")
            && !signature.is_empty()
        {
            follow(&runtime.join("hypr").join(signature), cx);
        }
        Self::default()
    }
}

// Use the same read-only IPC as hyprctl -j getoption decoration:rounding.
// Never block the UI thread or spawn a command for each compositor reload.
fn query(dir: &Path) -> Option<Radius> {
    let mut socket = UnixStream::connect(dir.join(".socket.sock")).ok()?;
    let timeout = Some(Duration::from_millis(500));
    socket.set_read_timeout(timeout).ok()?;
    socket.set_write_timeout(timeout).ok()?;
    socket.write_all(b"j/getoption decoration:rounding").ok()?;
    let reply: serde_json::Value = serde_json::from_reader(socket.take(4096)).ok()?;
    Some(Radius(u16::try_from(reply["int"].as_u64()?).ok()?))
}

fn on_reload(mut reader: impl BufRead, mut refresh: impl FnMut()) {
    let mut line = Vec::new();
    while let Ok(1..) = reader.read_until(b'\n', &mut line) {
        if line.starts_with(b"configreloaded>>") && line.ends_with(b"\n") {
            refresh();
        }
        line.clear();
    }
}

fn listen(dir: &Path, tx: &async_channel::Sender<Radius>) {
    let mut delay = 1;
    let mut initial = true;
    while !tx.is_closed() {
        let events = UnixStream::connect(dir.join(".socket2.sock"));
        let refresh = || {
            if let Some(value) = query(dir) {
                _ = tx.force_send(value);
            }
        };
        if initial || events.is_ok() {
            refresh();
            initial = false;
        }
        if let Ok(socket) = events {
            delay = 1;
            on_reload(BufReader::new(socket), refresh);
        }
        // Reconnect only after a lost connection. Re-read on connect in case
        // the desktop changed while the event stream was unavailable.
        thread::sleep(Duration::from_secs(delay));
        delay = (delay * 2).min(60);
    }
}

fn follow(dir: &Path, cx: &mut App) {
    let dir = dir.to_owned();
    let (tx, rx) = async_channel::bounded(1);
    if let Err(error) = thread::Builder::new()
        .name("dashtext-rounding".into())
        .spawn(move || listen(&dir, &tx))
    {
        log::warn!("could not follow Hyprland rounding: {error}");
        return;
    }
    cx.spawn(async move |cx| {
        while let Ok(value) = rx.recv().await {
            cx.update(|cx| {
                if value != *cx.global::<Radius>() {
                    cx.set_global(value);
                    if cx.has_global::<SystemThemes>() {
                        Theme::update(cx, |theme| value.apply(theme));
                    }
                }
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_only_complete_reload_events() {
        let events=b"activewindow>>other,configreloaded>>\nconfigreloaded>>\nworkspace>>4\nconfigreloaded>>";
        let mut changes = 0;
        on_reload(BufReader::with_capacity(4, &events[..]), || changes += 1);
        assert_eq!(changes, 1);
    }

    #[test]
    fn queries_the_effective_radius_and_rejects_invalid_replies() {
        let dir = tempfile::tempdir().expect("tempdir");
        let listener = std::os::unix::net::UnixListener::bind(dir.path().join(".socket.sock"))
            .expect("listener");
        for (payload, want) in [
            (r#"{"int":11}"#, Some(11)),
            (r#"{"int":-1}"#, None),
            ("broken", None),
        ] {
            thread::scope(|scope| {
                let server = scope.spawn(|| {
                    let (mut stream, _) = listener.accept().expect("connection");
                    let request = b"j/getoption decoration:rounding";
                    let mut bytes = vec![0; request.len()];
                    stream.read_exact(&mut bytes).expect("request");
                    assert_eq!(bytes, request);
                    stream.write_all(payload.as_bytes()).expect("reply");
                });
                assert_eq!(query(dir.path()).map(|r| r.0), want);
                server.join().expect("server");
            });
        }
    }

    #[test]
    fn shell_override_wins_until_removed() {
        let root = tempfile::tempdir().expect("tempdir");
        let user = root.path().join("user");
        let theme = root.path().join("theme");
        assert!((scale(&user, &theme) - 1.).abs() < f32::EPSILON);
        fs::write(
            &theme,
            "[font] # theme\nbase-size = 15\n[bar]\nbase-size = 17\nwidth = 12 3",
        )
        .expect("theme");
        assert!((scale(&user, &theme) - 1.25).abs() < f32::EPSILON);
        fs::write(&user, "[font]\n base-size = \"18\" # user").expect("override");
        assert!((scale(&user, &theme) - 1.5).abs() < f32::EPSILON);
        fs::write(&user, "[font]\nbase-size = -1").expect("invalid");
        assert!((scale(&user, &theme) - 1.25).abs() < f32::EPSILON);
        fs::remove_file(&user).expect("reset");
        fs::remove_file(&theme).expect("reset");
        assert!((scale(&user, &theme) - 1.).abs() < f32::EPSILON);
    }
}
