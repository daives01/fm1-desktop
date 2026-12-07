use crate::{diag::Diag, fs};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Host {
    dir: Option<PathBuf>,
    diag: Diag,
    _lock: Option<fs::File>,
}

impl Host {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join(".lock"))?;
        lock.try_lock()
            .context("This firmware state is already open in another session")?;
        Ok(Self {
            dir: Some(dir.into()),
            diag: Diag::default(),
            _lock: Some(lock),
        })
    }

    pub fn detached() -> Self {
        Self::default()
    }

    pub fn with_diag(mut self, diag: Diag) -> Self {
        self.diag = diag;
        self
    }

    pub fn diag(&self) -> &Diag {
        &self.diag
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }
}
