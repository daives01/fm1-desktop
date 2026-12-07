use crate::fs;
use crate::{
    catalog,
    diag::{Diag, Event},
    paths,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
use web_time::{Instant, SystemTime};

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
    pub what: String,
    pub link: String,
    pub added: String,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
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

pub fn file(home: &Path, id: &str) -> PathBuf {
    dir(home).join(format!("{id}.fwsc"))
}

fn safe_id(id: &str) -> bool {
    (1..=70).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn safe_path(path: &str) -> bool {
    path.ends_with(".fwsc")
        && path.split('/').all(|part| !part.is_empty() && part != "..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/+".contains(&b))
}

fn safe_url(url: &str) -> bool {
    url.strip_prefix("https://")
        .is_some_and(|rest| safe_path(rest) && !rest.starts_with('/'))
}

fn text(entry: &Value, key: &str) -> Option<String> {
    entry[key].as_str().map(str::to_owned)
}

fn read(entry: &Value) -> Option<Item> {
    let devices = entry["devices"].as_array()?;
    let item = Item {
        id: text(entry, "id")?,
        name: text(entry, "name")?,
        author: text(entry, "author").unwrap_or_default(),
        kind: text(entry, "kind")
            .or_else(|| entry["kind"][0].as_str().map(str::to_owned))
            .unwrap_or_default(),
        version: text(entry, "version")?,
        pkg: text(entry, "pkg")?,
        sha256: text(entry, "sha256")?.to_lowercase(),
        size: entry["size"].as_u64()?,
        installs: entry["installs"].as_u64().unwrap_or(0),
        beta: entry["beta"].as_bool().unwrap_or(false),
        what: text(entry, "what").unwrap_or_default(),
        link: ["source", "site"]
            .into_iter()
            .filter_map(|key| text(entry, key))
            .chain(text(entry, "repo").map(|repo| format!("https://github.com/{repo}")))
            .find(|url| url.starts_with("https://"))
            .unwrap_or_default(),
        added: text(entry, "added").unwrap_or_default(),
    };
    (devices.iter().any(|d| d == FM1)
        && safe_id(&item.id)
        && ((item.pkg.starts_with("fw/") && safe_path(&item.pkg)) || safe_url(&item.pkg))
        && item.size <= PACKAGE_LIMIT
        && item.sha256.len() == 64
        && item.sha256.bytes().all(|b| b.is_ascii_hexdigit()))
    .then_some(item)
}

impl Item {
    pub fn url(&self) -> String {
        if safe_url(&self.pkg) {
            self.pkg.clone()
        } else {
            format!("{SITE}/{}", self.pkg)
        }
    }

    pub fn search(&self) -> String {
        format!(
            "{} {} {} {} {}",
            self.name, self.author, self.kind, self.id, self.what
        )
        .to_lowercase()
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
        let mut items: Vec<Item> = entries.iter().filter_map(read).collect();
        items.sort_by(|a, b| {
            b.installs
                .cmp(&a.installs)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        items.dedup_by(|b, a| a.id.eq_ignore_ascii_case(&b.id));
        Ok(Self { items })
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

fn save_installed(home: &Path, all: BTreeMap<String, Installed>) -> Result<()> {
    let map: serde_json::Map<String, Value> = all
        .into_iter()
        .map(|(id, i)| {
            let entry = json!({ "version": i.version, "sha256": i.sha256 });
            (id, entry)
        })
        .collect();
    paths::replace(
        &dir(home).join("installed.json"),
        &serde_json::to_vec_pretty(&map)?,
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn fetch(url: &str, limit: u64) -> Result<Vec<u8>> {
    fetch_with(url, limit, &[])
}

#[cfg(not(target_arch = "wasm32"))]
pub fn fetch_with(url: &str, limit: u64, extra: &[&str]) -> Result<Vec<u8>> {
    let output = std::process::Command::new("/usr/bin/curl")
        .args(["-q", "--fail", "--silent", "--show-error", "--location"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args([
            "--connect-timeout",
            "10",
            "--max-time",
            "120",
            "--retry",
            "2",
        ])
        .args(["--user-agent", "fm1-desktop"])
        .args(extra)
        .args(["--max-filesize", &limit.to_string(), url])
        .output()
        .context("Run curl")?;
    if !output.status.success() {
        anyhow::bail!(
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

#[cfg(not(target_arch = "wasm32"))]
pub fn refresh(home: &Path) -> Result<()> {
    save_catalog(home, &fetch(&catalog_url(), CATALOG_LIMIT)?)
}

#[cfg(target_arch = "wasm32")]
pub async fn refresh(home: &Path) -> Result<()> {
    let bytes = crate::web::fetch(&catalog_url(), CATALOG_LIMIT).await?;
    save_catalog(home, &bytes)
}

fn catalog_url() -> String {
    format!("{SITE}/catalog.json")
}

fn save_catalog(home: &Path, bytes: &[u8]) -> Result<()> {
    Catalog::parse(bytes)?;
    paths::replace(&dir(home).join("catalog.json"), bytes)
}

fn verify(item: &Item, bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() as u64 <= PACKAGE_LIMIT,
        "{}: the download is over 64 MiB",
        item.id
    );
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
    catalog::check(bytes).with_context(|| format!("{} is not a usable package", item.id))
}

pub fn install(home: &Path, item: &Item, bytes: &[u8]) -> Result<PathBuf> {
    verify(item, bytes)?;
    let path = file(home, &item.id);
    paths::replace(&path, bytes)?;
    let mut all = installed(home);
    all.insert(
        item.id.clone(),
        Installed {
            version: item.version.clone(),
            sha256: item.sha256.clone(),
        },
    );
    save_installed(home, all)?;
    Ok(path)
}

pub fn remove(home: &Path, id: &str) -> Result<()> {
    ensure!(safe_id(id), "{id} is not a firmware ID");
    let path = file(home, id);
    if fs::metadata(&path).is_ok() {
        fs::remove_file(&path).with_context(|| format!("Remove {}", path.display()))?;
    }
    let mut all = installed(home);
    if all.remove(id).is_some() {
        save_installed(home, all)?;
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn get(home: &Path, item: &Item, diag: &Diag) -> Result<PathBuf> {
    let began = Instant::now();
    finish(home, item, diag, began, fetch(&item.url(), PACKAGE_LIMIT))
}

#[cfg(target_arch = "wasm32")]
pub async fn get(home: &Path, item: &Item, diag: &Diag) -> Result<PathBuf> {
    let began = Instant::now();
    let fetched = crate::web::fetch(&item.url(), PACKAGE_LIMIT).await;
    finish(home, item, diag, began, fetched)
}

fn finish(
    home: &Path,
    item: &Item,
    diag: &Diag,
    began: Instant,
    fetched: Result<Vec<u8>>,
) -> Result<PathBuf> {
    let mut bytes = 0;
    let result = fetched.and_then(|data| {
        bytes = data.len() as u64;
        install(home, item, &data)
    });
    let error = result.as_ref().err().map(|e| format!("{e:#}"));
    diag.emit(Event::Hub {
        id: &item.id,
        version: &item.version,
        bytes,
        ms: began.elapsed().as_secs_f64() * 1000.,
        error: error.as_deref(),
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firmware::fixture;

    fn entry(id: &str, version: &str, bytes: &[u8]) -> Value {
        json!({
            "id": id, "name": id, "author": "x", "kind": "synth",
            "version": version, "pkg": format!("fw/{id}.fwsc"), "devices": [FM1],
            "size": bytes.len(), "installs": 3,
            "sha256": format!("{:x}", Sha256::digest(bytes)),
        })
    }

    fn catalog_of(entries: Vec<Value>) -> Catalog {
        let value = json!({ "license": {"attribution": "Hub"}, "firmwares": entries });
        Catalog::parse(value.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn hostile_catalog_entries_are_dropped() {
        let with = |id: &str, pkg: &str| {
            let mut e = entry(id, "1", fixture::SYNTH);
            e["pkg"] = json!(pkg);
            e
        };
        let catalog = catalog_of(vec![
            with("ok", "fw/ok.fwsc"),
            with("../up", "fw/up.fwsc"),
            with("dots", "fw/../../x.fwsc"),
            with("plain", "http://example.com/x.fwsc"),
            with("rooted", "https:///etc/x.fwsc"),
            with("other", "fw/x.sh"),
        ]);
        let ids: Vec<_> = catalog.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["ok"]);
    }

    #[test]
    fn installs_are_verified_and_keep_their_saves_across_updates() {
        let home = std::env::temp_dir().join(format!("fm1-hub-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let (v1, v2) = (fixture::SYNTH, fixture::CHECKERBOARD);

        let first = catalog_of(vec![entry("synth", "1", v1)]);
        let item = first.find("synth").unwrap();
        assert!(install(&home, item, v2).is_err());
        assert!(!file(&home, "synth").exists());
        let path = install(&home, item, v1).unwrap();
        let state = catalog::state(&home, &path, v1);
        assert!(first.updates(&installed(&home)).is_empty());

        let next = catalog_of(vec![entry("synth", "2", v2)]);
        assert_eq!(next.updates(&installed(&home)).len(), 1);
        let path = install(&home, next.find("synth").unwrap(), v2).unwrap();
        assert_eq!(catalog::state(&home, &path, v2), state);
        assert!(next.updates(&installed(&home)).is_empty());

        remove(&home, "synth").unwrap();
        assert!(!path.exists() && installed(&home).is_empty());
        fs::remove_dir_all(home).unwrap();
    }
}
