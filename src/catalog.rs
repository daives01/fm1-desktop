use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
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
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub search: String,
}

fn title(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    if let Some((name, digest)) = stem.rsplit_once('-')
        && digest.len() == 12
        && digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        name.into()
    } else {
        stem.into()
    }
}

pub fn list() -> Vec<Entry> {
    let home = root();
    let hub = home.join("HubFirmware").canonicalize().ok();
    let names: BTreeMap<String, String> = hub
        .as_ref()
        .and_then(|path| fs::read(path.join("catalog.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|catalog| {
            catalog["firmware"].as_array().map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| {
                        let id = entry["id"].as_str()?;
                        let hash = entry["sha256"].as_str()?.get(..12)?;
                        let name = entry["name"].as_str()?;
                        Some((format!("{id}-{hash}.wasm"), name.to_owned()))
                    })
                    .collect()
            })
        })
        .unwrap_or_default();
    let mut paths = BTreeMap::new();
    // Keep a reference to the resolved snapshot so a sync cannot invalidate an open library.
    for directory in std::iter::once(home.join("Firmware")).chain(hub) {
        for entry in fs::read_dir(directory)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
        {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("wasm"))
                && path.is_file()
            {
                paths.insert(entry.file_name(), path);
            }
        }
    }
    paths
        .into_iter()
        .map(|(file, path)| {
            let id = title(&path);
            let name = names
                .get(file.to_string_lossy().as_ref())
                .cloned()
                .unwrap_or_else(|| id.clone());
            let search = format!("{name} {id}").to_lowercase();
            Entry { path, name, search }
        })
        .collect()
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
