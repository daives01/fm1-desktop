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
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
        .join("Downloads")
}

pub fn interface() -> PathBuf {
    home().join("Interface.json")
}

#[cfg(test)]
fn platform_home() -> PathBuf {
    std::env::temp_dir().join(format!("fm1-desktop-test-{}", std::process::id()))
}

#[cfg(all(not(test), target_os = "macos"))]
fn platform_home() -> PathBuf {
    user_home().join("Library/Application Support/FM-1 Desktop")
}

#[cfg(all(not(test), windows))]
fn platform_home() -> PathBuf {
    std::env::var_os("APPDATA")
        .map_or_else(user_home, PathBuf::from)
        .join("FM-1 Desktop")
}

#[cfg(all(not(test), unix, not(target_os = "macos")))]
fn platform_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map_or_else(|| user_home().join(".local/share"), PathBuf::from)
        .join("fm1-desktop")
}

#[cfg(not(test))]
fn user_home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
}
