use crate::fs;
use crate::{firmware, hub, paths};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

pub struct Entry {
    pub path: PathBuf,
    pub key: String,
    pub name: String,
    pub search: String,
    pub update: bool,
    pub hub: bool,
    pub favorite: bool,
}

impl Entry {
    pub fn native(&self) -> bool {
        self.path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("fwsc"))
    }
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

pub fn favorites(home: &Path) -> BTreeSet<String> {
    fs::read(home.join("Favorites.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_favorites(home: &Path, keys: &BTreeSet<String>) -> Result<()> {
    paths::replace(
        &home.join("Favorites.json"),
        &serde_json::to_vec_pretty(keys)?,
    )
}

pub fn list(home: &Path, favorites: &BTreeSet<String>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = fs::read_dir(home.join("Firmware"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            paths::is_file(path)
                && path.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("wasm") || ext.eq_ignore_ascii_case("fwsc")
                })
        })
        .map(|path| {
            let name = title(&path);
            Entry {
                key: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
                search: name.to_lowercase(),
                name,
                path,
                update: false,
                hub: false,
                favorite: false,
            }
        })
        .collect();
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    entries.extend(installed_from_hub(home));
    for entry in &mut entries {
        entry.favorite = favorites.contains(&entry.key);
    }
    entries.sort_by_key(|entry| !entry.favorite);
    entries
}

fn installed_from_hub(home: &Path) -> Vec<Entry> {
    let catalog = hub::load(home);
    hub::installed(home)
        .into_iter()
        .filter_map(|(id, installed)| {
            let path = hub::file(home, &id, installed.source);
            let item = catalog.find(&id);
            let name = item.map_or_else(|| id.clone(), |item| item.name.clone());
            paths::is_file(&path).then(|| Entry {
                path,
                search: format!("{name} {id}").to_lowercase(),
                name,
                update: item.is_some_and(|item| item.is_update(&installed)),
                key: id,
                hub: true,
                favorite: false,
            })
        })
        .collect()
}

pub fn remove(home: &Path, entry: &Entry) -> Result<()> {
    if entry.hub {
        hub::remove(home, &entry.key)
    } else {
        fs::remove_file(&entry.path).with_context(|| format!("Remove {}", entry.path.display()))
    }
}

pub fn check(bytes: &[u8]) -> Result<()> {
    if !bytes.starts_with(b"\0asm") {
        firmware::check_package(bytes).context("Expected VIBE WASM or an FM-1 .fwsc package")?;
    }
    Ok(())
}

pub fn bytes(path: &Path) -> Result<Vec<u8>> {
    let f = fs::File::open(path).with_context(|| format!("Open {}", path.display()))?;
    use std::io::Read;
    let mut bytes = Vec::new();
    f.take(64 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 64 * 1024 * 1024, "Firmware is over 64 MiB");
    check(&bytes)?;
    Ok(bytes)
}

pub fn state(home: &Path, path: &Path, bytes: &[u8]) -> PathBuf {
    let key = match path.file_stem() {
        Some(id) if path.parent() == Some(hub::dir(home).as_path()) => {
            format!("hub-{}", id.to_string_lossy())
        }
        _ => format!("{:x}", Sha256::digest(bytes)),
    };
    home.join("State").join(key)
}
pub fn import(home: &Path, path: &Path) -> Result<PathBuf> {
    let name = path
        .file_stem()
        .context("Missing firmware name")?
        .to_string_lossy();
    import_bytes(home, &name, &bytes(path)?)
}

pub fn import_bytes(home: &Path, stem: &str, bytes: &[u8]) -> Result<PathBuf> {
    ensure!(bytes.len() <= 64 * 1024 * 1024, "Firmware is over 64 MiB");
    check(bytes)?;
    let dir = home.join("Firmware");
    fs::create_dir_all(&dir)?;
    let stem: String = stem.chars().take(70).collect();
    let digest = format!("{:x}", Sha256::digest(bytes));
    let ext = if bytes.starts_with(b"\0asm") {
        "wasm"
    } else {
        "fwsc"
    };
    let dst = dir.join(format!("{stem}-{}.{ext}", &digest[..12]));
    if fs::metadata(&dst).is_ok() {
        return Ok(dst);
    }
    paths::replace(&dst, bytes)?;
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_each_build_once_and_favorites_lead_the_library() -> Result<()> {
        let home = std::env::temp_dir().join(format!("fm1-catalog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home)?;
        let source = home.join("My Synth.wasm");
        fs::write(&source, b"\0asm\x01\0\0\0")?;
        let imported = import(&home, &source)?;
        assert_eq!(import(&home, &source)?, imported);
        fs::write(&source, b"\0asm\x01\0\0\0\0")?;
        let other = import(&home, &source)?;
        assert_ne!(other, imported);
        fs::write(home.join("raw.fwsc"), [0x5a; 4096])?;
        assert!(import(&home, &home.join("raw.fwsc")).is_err());
        fs::write(home.join("text.wasm"), b"not wasm")?;
        assert!(import(&home, &home.join("text.wasm")).is_err());

        let none = BTreeSet::new();
        let plain = list(&home, &none);
        assert_eq!(plain.len(), 2);
        let last = plain[1].key.clone();
        save_favorites(&home, &BTreeSet::from([last.clone()]))?;
        let library = list(&home, &favorites(&home));
        assert_eq!(library[0].key, last);
        assert!(library[0].favorite && !library[1].favorite);
        remove(&home, &library[0])?;
        assert_eq!(list(&home, &none).len(), 1);
        fs::remove_dir_all(home)?;
        Ok(())
    }
}
