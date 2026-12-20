use std::path::Path;
use std::path::PathBuf;

use anyhow::Context as _;
use directories::ProjectDirs;

/// Filesystem locations used by Dashtext.
///
/// On Linux these follow the XDG Base Directory specification:
///
/// | What                      | Where                                   |
/// | ------------------------- | --------------------------------------- |
/// | Draft library (user data) | `$XDG_DATA_HOME/dashtext/library.db`    |
/// | Instance socket           | `$XDG_RUNTIME_DIR/dashtext/dashtext.sock` |
///
/// macOS and Windows use their platform conventions via `directories`.
#[derive(Clone, Debug)]
pub struct Paths {
    data_dir: PathBuf,
    runtime_dir: PathBuf,
}

impl Paths {
    fn project_dirs() -> anyhow::Result<ProjectDirs> {
        ProjectDirs::from("app", "dashtext", "Dashtext")
            .context("could not determine the home directory")
    }

    pub fn actions() -> anyhow::Result<PathBuf> {
        #[cfg(test)]
        if let Some(path) = crate::test_support::ACTIONS.with_borrow(Clone::clone) {
            return Ok(path);
        }
        #[cfg(windows)]
        if std::env::var_os("DASHTEXT_TEST_HOME").is_some() {
            return Ok(Self::resolve()?.data_dir.join("actions"));
        }
        Ok(Self::project_dirs()?.config_dir().join("actions"))
    }

    pub fn resolve() -> anyhow::Result<Self> {
        // Windows Known Folders ignore HOME and APPDATA overrides. Keep
        // offline smoke tests out of the signed-in user's library.
        #[cfg(windows)]
        if let Some(home) = std::env::var_os("DASHTEXT_TEST_HOME") {
            let dir = PathBuf::from(home);
            anyhow::ensure!(
                dir.is_absolute() && std::env::var("DASHTEXT_SYNC_OFF").as_deref() == Ok("1"),
                "DASHTEXT_TEST_HOME requires an absolute path and DASHTEXT_SYNC_OFF=1"
            );
            return Ok(Self {
                data_dir: dir.clone(),
                runtime_dir: dir,
            });
        }
        let dirs = Self::project_dirs()?;
        let data_dir = dirs.data_dir().to_path_buf();
        // Without `$XDG_RUNTIME_DIR` (or off Linux) keep the socket beside
        // the library; it is private to the user either way.
        let runtime_dir = dirs
            .runtime_dir()
            .map_or_else(|| data_dir.clone(), Path::to_path_buf);
        // The per-app runtime directory is shared between Flatpak launches.
        #[cfg(target_os = "linux")]
        let runtime_dir = if std::env::var("FLATPAK_ID").as_deref() == Ok(crate::app::APP_ID) {
            directories::BaseDirs::new()
                .and_then(|base| {
                    base.runtime_dir()
                        .map(|dir| dir.join("app").join(crate::app::APP_ID))
                })
                .unwrap_or_else(|| data_dir.clone())
        } else {
            runtime_dir
        };
        #[cfg(target_os = "linux")]
        anyhow::ensure!(
            std::env::var("DASHTEXT_SYNC_PREVIEW").as_deref() != Ok("1"),
            "The isolated sync preview has ended. Remove DASHTEXT_SYNC_PREVIEW to open the regular library."
        );
        Ok(Self {
            data_dir,
            runtime_dir,
        })
    }

    /// Every location inside `dir`, for tests.
    #[cfg(test)]
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            data_dir: dir.to_path_buf(),
            runtime_dir: dir.to_path_buf(),
        }
    }

    /// Creates the directories that must exist before the app writes to them.
    pub fn ensure(&self) -> anyhow::Result<()> {
        for dir in [&self.data_dir, &self.runtime_dir] {
            create_private_dir(dir)
                .with_context(|| format!("could not create {}", dir.display()))?;
        }
        Ok(())
    }

    pub fn markdown_recovery(&self) -> PathBuf {
        self.data_dir.join("markdown-recovery")
    }

    pub fn library(&self) -> PathBuf {
        self.data_dir.join("library.db")
    }

    #[cfg(unix)]
    pub fn socket(&self) -> PathBuf {
        self.runtime_dir.join("dashtext.sock")
    }
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}
