use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn root() -> PathBuf {
    if let Some(path) = std::env::var_os("FM1_HOME") {
        return path.into();
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library/Application Support/FM-1 Desktop")
}
pub fn list() -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(root().join("Firmware"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("wasm"))
        })
        .collect();
    paths.sort();
    paths
}
pub fn bytes(path: &Path) -> Result<Vec<u8>> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("fwsc"))
    {
        anyhow::bail!("Raw FM-1 package. Open it with fm1-live or import a converted VIBE WASM.");
    }
    let f = fs::File::open(path).with_context(|| format!("Open {}", path.display()))?;
    use std::io::Read;
    let mut bytes = Vec::new();
    f.take(64 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= 64 * 1024 * 1024 && bytes.starts_with(b"\0asm"),
        "Expected a VIBE WASM file up to 64 MiB"
    );
    Ok(bytes)
}
pub fn state(bytes: &[u8]) -> PathBuf {
    root()
        .join("State")
        .join(format!("{:x}", Sha256::digest(bytes)))
}
pub fn import(path: &Path) -> Result<PathBuf> {
    let bytes = bytes(path)?;
    let dir = root().join("Firmware");
    fs::create_dir_all(&dir)?;
    let stem = path
        .file_stem()
        .context("Missing firmware name")?
        .to_string_lossy();
    let stem: String = stem.chars().take(70).collect();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let dst = dir.join(format!("{stem}-{}.wasm", &digest[..12]));
    if dst.exists() {
        return Ok(dst);
    }
    let temp = dir.join(format!(".{digest}.{}", std::process::id()));
    fs::write(&temp, bytes)?;
    fs::rename(&temp, &dst)?;
    Ok(dst)
}
