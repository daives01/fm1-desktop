use crate::fs;
use anyhow::{Context, Result};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

struct Roots {
    home: PathBuf,
    media: PathBuf,
}

static ROOTS: OnceLock<Roots> = OnceLock::new();

fn roots() -> &'static Roots {
    ROOTS.get_or_init(|| {
        let home = std::env::var_os("FM1_HOME").map_or_else(platform_home, PathBuf::from);
        let media = std::env::var_os("FM1_MEDIA").map_or_else(|| home.join("Media"), PathBuf::from);
        Roots { home, media }
    })
}

pub fn isolate(home: PathBuf) {
    let media = home.join("Media");
    assert!(
        ROOTS.set(Roots { home, media }).is_ok(),
        "app data paths are chosen before first use"
    );
}

pub fn home() -> &'static Path {
    &roots().home
}

pub fn media() -> &'static Path {
    &roots().media
}

pub fn compiled() -> PathBuf {
    home().join("Compiled")
}

pub fn downloads() -> PathBuf {
    user_home().join("Downloads")
}

pub fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let name = path
        .file_name()
        .context("Missing file name")?
        .to_string_lossy();
    let part = path.with_file_name(format!(".{name}.part"));
    fs::create_dir_all(path.parent().context("Missing folder")?)?;
    let result = fs::write(&part, bytes)
        .and_then(|()| fs::rename(&part, path))
        .with_context(|| format!("Write {}", path.display()));
    if result.is_err() {
        drop(fs::remove_file(&part));
    }
    result
}

pub fn is_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn prefs() -> rune::prefs::Prefs {
    rune::prefs::Prefs::at(home().join("Interface.json"))
}

#[cfg(target_arch = "wasm32")]
pub fn prefs() -> rune::prefs::Prefs {
    rune::prefs::Prefs::open("fm1-desktop")
}

#[cfg(test)]
fn platform_home() -> PathBuf {
    std::env::temp_dir().join(format!("fm1-desktop-test-{}", std::process::id()))
}

#[cfg(all(not(test), target_arch = "wasm32"))]
fn platform_home() -> PathBuf {
    PathBuf::from("/FM-1 Desktop")
}

#[cfg(all(not(test), not(target_arch = "wasm32")))]
fn platform_home() -> PathBuf {
    user_home().join("Library/Application Support/FM-1 Desktop")
}

fn user_home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from)
}
