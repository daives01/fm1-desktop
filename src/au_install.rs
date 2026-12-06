use crate::diag::{Diag, Event};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf, process::Command, thread};

const COMPONENT: &str = "FM-1 Desktop.component";
const BINARY: &str = "Contents/MacOS/FM-1 Desktop";

pub fn install_in_background(diag: Diag) {
    thread::spawn(move || match install() {
        Ok(Some(path)) => diag.emit(Event::Log(&format!("Installed {}", path.display()))),
        Ok(None) => {}
        Err(error) => diag.emit(Event::Log(&format!("AU install failed: {error:#}"))),
    });
}

fn install() -> Result<Option<PathBuf>> {
    let Some(bundled) = bundled() else {
        return Ok(None);
    };
    let components = PathBuf::from(std::env::var_os("HOME").context("No HOME")?)
        .join("Library/Audio/Plug-Ins/Components");
    let target = components.join(COMPONENT);
    let digest = |path: PathBuf| fs::read(path).ok().map(Sha256::digest);
    if digest(bundled.join(BINARY)) == digest(target.join(BINARY)) {
        return Ok(None);
    }
    fs::create_dir_all(&components)?;
    let staged = components.join("FM-1 Desktop.new");
    let _ = fs::remove_dir_all(&staged);
    let copied = Command::new("/usr/bin/ditto")
        .arg(&bundled)
        .arg(&staged)
        .status()?;
    ensure!(copied.success(), "ditto failed");
    let _ = fs::remove_dir_all(&target);
    fs::rename(&staged, &target)?;
    Ok(Some(target))
}

fn bundled() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let path = exe.parent()?.parent()?.join("PlugIns").join(COMPONENT);
    path.join(BINARY).is_file().then_some(path)
}
