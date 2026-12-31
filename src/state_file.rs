//! Files in `state_dir`, one per person and kind, such as `alice.poll.json`.
//!
//! A file is written to a temporary file, renamed and its directory synced, so a crash or
//! power loss leaves either the old file or the new one, never half of one.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StateFileError {
    #[error("cannot access state file '{path}'")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("state file '{path}' is not valid JSON")]
    Decode {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("cannot encode state file '{path}'")]
    Encode {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

#[derive(Debug, Clone)]
pub struct StateDir {
    dir: PathBuf,
}

impl StateDir {
    pub fn new(dir: PathBuf) -> StateDir {
        StateDir { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// `None` when the file does not exist yet.
    pub async fn load<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, StateFileError> {
        let Some(bytes) = self.load_bytes(name).await? else {
            return Ok(None);
        };
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|source| StateFileError::Decode {
                path: self.path(name),
                source,
            })
    }

    pub async fn save<T: Serialize>(&self, name: &str, value: &T) -> Result<(), StateFileError> {
        let bytes = serde_json::to_vec_pretty(value).map_err(|source| StateFileError::Encode {
            path: self.path(name),
            source,
        })?;
        self.save_bytes(name, &bytes).await
    }

    /// `None` when the file does not exist yet.
    pub async fn load_bytes(&self, name: &str) -> Result<Option<Vec<u8>>, StateFileError> {
        let path = self.path(name);
        match tokio::fs::read(&path).await {
            Ok(bytes) => Ok(Some(bytes)),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(StateFileError::Io { path, source }),
        }
    }

    /// Readable by the owner only, since token files hold secrets.
    pub async fn save_bytes(&self, name: &str, bytes: &[u8]) -> Result<(), StateFileError> {
        let path = self.path(name);
        let temporary = self.path(&format!("{name}.tmp"));
        let io_error = |path: &Path| {
            let path = path.to_owned();
            move |source| StateFileError::Io { path, source }
        };

        tokio::fs::create_dir_all(&self.dir)
            .await
            .map_err(io_error(&self.dir))?;
        write_private(&temporary, bytes)
            .await
            .map_err(io_error(&temporary))?;
        tokio::fs::rename(&temporary, &path)
            .await
            .map_err(io_error(&path))?;
        sync_dir(&self.dir).await.map_err(io_error(&self.dir))
    }
}

async fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;

    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    options.mode(0o600);

    let mut file = options.open(path).await?;
    file.write_all(bytes).await?;
    file.sync_all().await
}

/// A rename is only durable once the directory is synced. Without it, a power loss can
/// bring back the old file, such as a token whose refresh token Oura has already spent.
#[cfg(unix)]
async fn sync_dir(dir: &Path) -> std::io::Result<()> {
    tokio::fs::File::open(dir).await?.sync_all().await
}

/// Windows cannot open a directory as a file; NTFS journals the rename.
#[cfg(not(unix))]
async fn sync_dir(_: &Path) -> std::io::Result<()> {
    Ok(())
}
