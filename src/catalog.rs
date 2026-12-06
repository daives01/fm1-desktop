use crate::{firmware, hub};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub search: String,
    pub update: bool,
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

pub fn list(home: &Path) -> Vec<Entry> {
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
    for directory in std::iter::once(home.join("Firmware")).chain(hub) {
        for entry in fs::read_dir(directory)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
        {
            let path = entry.path();
            if path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("wasm") || ext.eq_ignore_ascii_case("fwsc")
            }) && path.is_file()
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
            Entry {
                path,
                name,
                search,
                update: false,
            }
        })
        .chain(installed_from_hub(home))
        .collect()
}

fn installed_from_hub(home: &Path) -> Vec<Entry> {
    let catalog = hub::load(home);
    hub::installed(home)
        .into_iter()
        .filter(|(id, _)| hub::package(home, id).is_file())
        .map(|(id, installed)| {
            let item = catalog.find(&id);
            let name = item.map_or_else(|| id.clone(), |item| item.name.clone());
            Entry {
                path: hub::package(home, &id),
                search: format!("{name} {id}").to_lowercase(),
                name,
                update: item.is_some_and(|item| item.is_update(&installed)),
            }
        })
        .collect()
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
    let bytes = bytes(path)?;
    let dir = home.join("Firmware");
    fs::create_dir_all(&dir)?;
    let stem = path
        .file_stem()
        .context("Missing firmware name")?
        .to_string_lossy();
    let stem: String = stem.chars().take(70).collect();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let ext = if bytes.starts_with(b"\0asm") {
        "wasm"
    } else {
        "fwsc"
    };
    let dst = dir.join(format!("{stem}-{}.{ext}", &digest[..12]));
    if dst.exists() {
        return Ok(dst);
    }
    let temp = dir.join(format!(".{digest}.{}", std::process::id()));
    fs::write(&temp, bytes)?;
    fs::rename(&temp, &dst)?;
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_names_hub_firmware_and_imports_each_build_once() -> Result<()> {
        let home = std::env::temp_dir().join(format!("fm1-catalog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let hub = home.join("HubFirmware");
        fs::create_dir_all(&hub)?;
        let wasm = b"\0asm\x01\0\0\0";
        let digest = format!("{:x}", Sha256::digest(wasm));
        fs::write(hub.join(format!("jiant-{}.wasm", &digest[..12])), wasm)?;
        fs::write(
            hub.join("catalog.json"),
            serde_json::json!({"firmware": [{"id": "jiant", "sha256": digest, "name": "JIANT FM"}]})
                .to_string(),
        )?;
        let source = home.join("My Synth.wasm");
        fs::write(&source, wasm)?;
        let imported = import(&home, &source)?;
        assert_eq!(import(&home, &source)?, imported);
        fs::write(home.join("raw.fwsc"), [0x5a; 4096])?;
        assert!(import(&home, &home.join("raw.fwsc")).is_err());
        fs::write(home.join("text.wasm"), b"not wasm")?;
        assert!(import(&home, &home.join("text.wasm")).is_err());

        let library = list(&home);
        let names: Vec<_> = library.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["My Synth", "JIANT FM"]);
        assert_eq!(library[1].search, "jiant fm jiant");
        fs::remove_dir_all(home)?;
        Ok(())
    }
}
