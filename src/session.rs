//! The stored sign-in: one private JSON file in the user's config directory.

use crate::product;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    path::PathBuf,
};

/// It has no `Debug`, so its tokens cannot be printed by accident.
#[derive(Clone, Deserialize, Serialize)]
pub struct Session {
    /// The server that issued the tokens, and the only one they are sent to.
    pub url: String,
    pub client_id: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// The account used when a command has no `--account`.
    pub account: Option<String>,
}

fn directory() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os(product::CONFIG_DIR_VAR).filter(|path| !path.is_empty()) {
        return Ok(path.into());
    }
    Ok(dirs::config_dir()
        .context("this system has no config directory")?
        .join(product::BIN))
}

fn path() -> Result<PathBuf> {
    Ok(directory()?.join("session.json"))
}

pub fn load() -> Result<Option<Session>> {
    let path = path()?;
    match fs::read(&path) {
        // serde_json quotes unexpected values, which could be a token.
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| anyhow::anyhow!("{} is damaged. Delete it and sign in", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("could not read {}", path.display())),
    }
}

/// Replaces the file in one step. `tempfile` makes it readable by its owner only.
pub fn save(session: &Session) -> Result<()> {
    let path = path()?;
    let write = || -> Result<()> {
        let directory = directory()?;
        fs::create_dir_all(&directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(&serde_json::to_vec_pretty(session)?)?;
        file.as_file().sync_all()?;
        file.persist(&path)?;
        Ok(())
    };
    write().with_context(|| format!("could not write {}", path.display()))
}

pub fn remove() -> Result<()> {
    let path = path()?;
    match fs::remove_file(&path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("could not remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Held while the session changes, so two commands never spend the same
/// refresh token. It is released when the file is dropped.
pub async fn lock() -> Result<File> {
    let directory = directory()?;
    tokio::task::spawn_blocking(move || {
        fs::create_dir_all(&directory)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(directory.join("session.lock"))?;
        file.lock()?;
        Ok(file)
    })
    .await?
}
