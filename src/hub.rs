use crate::{
    catalog,
    diag::{Diag, Event},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant, SystemTime},
};

pub const SITE: &str = "https://thefirmwarehub.com";
const CATALOG_LIMIT: u64 = 16 * 1024 * 1024;
const PACKAGE_LIMIT: u64 = 64 * 1024 * 1024;
const FM1: &str = "m-vave-fm-1";
const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub author: String,
    pub kind: String,
    pub version: String,
    pub pkg: String,
    pub sha256: String,
    pub size: u64,
    pub installs: u64,
    pub beta: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub attribution: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub version: String,
    pub sha256: String,
}

pub fn dir(home: &Path) -> PathBuf {
    home.join("Hub")
}

pub fn package(home: &Path, id: &str) -> PathBuf {
    dir(home).join(format!("{id}.fwsc"))
}

fn safe_id(id: &str) -> bool {
    (1..=70).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn safe_pkg(pkg: &str) -> bool {
    pkg.ends_with(".fwsc")
        && pkg.split('/').all(|part| !part.is_empty() && part != "..")
        && pkg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
}

impl Item {
    fn read(entry: &Value) -> Option<Self> {
        let text = |key: &str| entry[key].as_str().map(str::to_owned);
        let devices = entry["devices"].as_array()?;
        let item = Self {
            id: text("id")?,
            name: text("name")?,
            author: text("author").unwrap_or_default(),
            kind: text("kind")
                .or_else(|| entry["kind"][0].as_str().map(str::to_owned))
                .unwrap_or_default(),
            version: text("version")?,
            pkg: text("pkg")?,
            sha256: text("sha256")?.to_lowercase(),
            size: entry["size"].as_u64()?,
            installs: entry["installs"].as_u64().unwrap_or(0),
            beta: entry["beta"].as_bool().unwrap_or(false),
        };
        (devices.iter().any(|d| d == FM1)
            && safe_id(&item.id)
            && safe_pkg(&item.pkg)
            && item.size <= PACKAGE_LIMIT
            && item.sha256.len() == 64
            && item.sha256.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(item)
    }

    pub fn url(&self) -> String {
        format!("{SITE}/{}", self.pkg)
    }

    pub fn search(&self) -> String {
        format!("{} {} {} {}", self.name, self.author, self.kind, self.id).to_lowercase()
    }

    pub fn is_update(&self, installed: &Installed) -> bool {
        installed.version != self.version || installed.sha256 != self.sha256
    }
}

impl Catalog {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let value: Value = serde_json::from_slice(bytes).context("Read the Hub catalog")?;
        let entries = value["firmwares"]
            .as_array()
            .context("The Hub catalog has no firmwares")?;
        let mut items: Vec<Item> = entries.iter().filter_map(Item::read).collect();
        items.sort_by(|a, b| {
            b.installs
                .cmp(&a.installs)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        items.dedup_by(|b, a| a.id.eq_ignore_ascii_case(&b.id));
        Ok(Self {
            attribution: value["license"]["attribution"]
                .as_str()
                .unwrap_or("Firmware list: The Firmware Hub")
                .to_owned(),
            items,
        })
    }

    pub fn find(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn updates(&self, installed: &BTreeMap<String, Installed>) -> Vec<&Item> {
        self.items
            .iter()
            .filter(|item| installed.get(&item.id).is_some_and(|i| item.is_update(i)))
            .collect()
    }
}

pub fn load(home: &Path) -> Catalog {
    fs::read(dir(home).join("catalog.json"))
        .ok()
        .and_then(|bytes| Catalog::parse(&bytes).ok())
        .unwrap_or_default()
}

pub fn stale(home: &Path) -> bool {
    fs::metadata(dir(home).join("catalog.json"))
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| SystemTime::now().duration_since(time).ok())
        .is_none_or(|age| age > MAX_AGE)
}

pub fn installed(home: &Path) -> BTreeMap<String, Installed> {
    let value: Value = fs::read(dir(home).join("installed.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, entry)| {
            Some((
                id.clone(),
                Installed {
                    version: entry["version"].as_str()?.to_owned(),
                    sha256: entry["sha256"].as_str()?.to_owned(),
                },
            ))
        })
        .collect()
}

fn record(home: &Path, item: &Item) -> Result<()> {
    let mut all = installed(home);
    all.insert(
        item.id.clone(),
        Installed {
            version: item.version.clone(),
            sha256: item.sha256.clone(),
        },
    );
    let map: serde_json::Map<String, Value> = all
        .into_iter()
        .map(|(id, i)| (id, json!({ "version": i.version, "sha256": i.sha256 })))
        .collect();
    write(
        &dir(home).join("installed.json"),
        &serde_json::to_vec_pretty(&map)?,
    )
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let name = path
        .file_name()
        .context("Missing file name")?
        .to_string_lossy();
    let part = path.with_file_name(format!(".{name}.part"));
    fs::create_dir_all(path.parent().context("Missing folder")?)?;
    fs::write(&part, bytes).with_context(|| format!("Write {}", part.display()))?;
    fs::rename(&part, path).with_context(|| format!("Replace {}", path.display()))
}

fn fetch(url: &str, limit: u64) -> Result<Vec<u8>> {
    let output = Command::new("/usr/bin/curl")
        .args(["-q", "--fail", "--silent", "--show-error"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args([
            "--connect-timeout",
            "10",
            "--max-time",
            "120",
            "--retry",
            "2",
        ])
        .args(["--max-filesize", &limit.to_string(), url])
        .output()
        .context("Run curl")?;
    if !output.status.success() {
        bail!(
            "Download failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    ensure!(
        output.stdout.len() as u64 <= limit,
        "Download exceeded {limit} bytes"
    );
    Ok(output.stdout)
}

pub fn refresh(home: &Path) -> Result<()> {
    let bytes = fetch(&format!("{SITE}/catalog.json"), CATALOG_LIMIT)?;
    Catalog::parse(&bytes)?;
    write(&dir(home).join("catalog.json"), &bytes)
}

pub fn install(home: &Path, item: &Item, bytes: &[u8]) -> Result<PathBuf> {
    ensure!(
        bytes.len() as u64 == item.size,
        "{}: expected {} bytes, got {}",
        item.id,
        item.size,
        bytes.len()
    );
    ensure!(
        format!("{:x}", Sha256::digest(bytes)) == item.sha256,
        "{}: the download does not match the catalog's SHA-256",
        item.id
    );
    catalog::check(bytes).with_context(|| format!("{} is not a usable package", item.id))?;
    let path = package(home, &item.id);
    write(&path, bytes)?;
    record(home, item)?;
    Ok(path)
}

pub fn get(home: &Path, item: &Item, diag: &Diag) -> Result<PathBuf> {
    let began = Instant::now();
    let result = fetch(&item.url(), item.size).and_then(|bytes| install(home, item, &bytes));
    let error = result.as_ref().err().map(|e| format!("{e:#}"));
    diag.emit(Event::Hub {
        id: &item.id,
        version: &item.version,
        bytes: item.size,
        ms: began.elapsed().as_secs_f64() * 1000.,
        error: error.as_deref(),
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::fixtures;

    fn catalog_of(version: &str, bytes: &[u8]) -> Catalog {
        let entry = json!({
            "id": "synth", "name": "Test Synth", "author": "x", "kind": "synth",
            "version": version, "pkg": "fw/synth.fwsc", "devices": [FM1],
            "size": bytes.len(), "installs": 3,
            "sha256": format!("{:x}", Sha256::digest(bytes)),
        });
        let value = json!({ "license": {"attribution": "Hub"}, "firmwares": [entry] });
        Catalog::parse(value.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn install_verifies_then_updates_in_place_and_keeps_state() {
        let home = std::env::temp_dir().join(format!("fm1-hub-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let (v1, v2) = (fixtures::SYNTH, fixtures::PLAIN);
        let first = catalog_of("1", v1);
        let item = first.find("synth").unwrap();

        assert!(install(&home, item, v2).is_err());
        assert!(!package(&home, "synth").exists());

        let path = install(&home, item, v1).unwrap();
        let state = catalog::state(&home, &path, v1);
        assert!(first.updates(&installed(&home)).is_empty());

        let second = catalog_of("2", v2);
        assert_eq!(second.updates(&installed(&home)).len(), 1);
        install(&home, second.find("synth").unwrap(), v2).unwrap();
        assert_eq!(fs::read(&path).unwrap(), v2);
        assert_eq!(catalog::state(&home, &path, v2), state);
        assert!(second.updates(&installed(&home)).is_empty());
        fs::remove_dir_all(home).unwrap();
    }
}
