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
const PLAYER: &str = "https://play.thefirmwarehub.com";
const CATALOG_LIMIT: u64 = 16 * 1024 * 1024;
const PACKAGE_LIMIT: u64 = 64 * 1024 * 1024;
const FM1: &str = "m-vave-fm-1";
const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Wasm,
    Native,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Wasm => "wasm",
            Source::Native => "native",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Source::Wasm => "wasm",
            Source::Native => "fwsc",
        }
    }

    fn other(self) -> Self {
        match self {
            Source::Wasm => Source::Native,
            Source::Native => Source::Wasm,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Native {
    pub pkg: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wasm {
    pub path: String,
    pub stamp: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub author: String,
    pub kind: String,
    pub version: String,
    pub native: Option<Native>,
    pub wasm: Option<Wasm>,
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
    pub source: Source,
    pub version: String,
    pub sha256: String,
    pub stamp: String,
}

pub fn dir(home: &Path) -> PathBuf {
    home.join("Hub")
}

pub fn file(home: &Path, id: &str, source: Source) -> PathBuf {
    dir(home).join(format!("{id}.{}", source.extension()))
}

fn safe_id(id: &str) -> bool {
    (1..=70).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn safe_path(path: &str, prefix: &str, extension: &str) -> bool {
    path.starts_with(prefix)
        && path.ends_with(extension)
        && path.split('/').all(|part| !part.is_empty() && part != "..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/+".contains(&b))
}

fn safe_url(url: &str) -> bool {
    url.strip_prefix("https://")
        .is_some_and(|rest| safe_path(rest, "", ".fwsc") && !rest.starts_with('/'))
}

fn normal(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn text(entry: &Value, key: &str) -> Option<String> {
    entry[key].as_str().map(str::to_owned)
}

struct Listed {
    item: Item,
    play: String,
}

impl Listed {
    fn read(entry: &Value) -> Option<Self> {
        let devices = entry["devices"].as_array()?;
        let native = Native {
            pkg: text(entry, "pkg")?,
            sha256: text(entry, "sha256")?.to_lowercase(),
            size: entry["size"].as_u64()?,
        };
        let play = entry["play"]
            .as_str()
            .and_then(|url| url.split_once("fw="))
            .map(|(_, id)| id.split('&').next().unwrap_or_default().to_owned())
            .unwrap_or_default();
        let item = Item {
            id: text(entry, "id")?,
            name: text(entry, "name")?,
            author: text(entry, "author").unwrap_or_default(),
            kind: text(entry, "kind")
                .or_else(|| entry["kind"][0].as_str().map(str::to_owned))
                .unwrap_or_default(),
            version: text(entry, "version")?,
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
            wasm: None,
            native: Some(native.clone()),
        };
        (devices.iter().any(|d| d == FM1)
            && safe_id(&item.id)
            && (safe_path(&native.pkg, "fw/", ".fwsc") || safe_url(&native.pkg))
            && native.size <= PACKAGE_LIMIT
            && native.sha256.len() == 64
            && native.sha256.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(Self { item, play })
    }
}

fn read_web(entry: &Value) -> Option<Item> {
    let file = entry["file"].as_str()?;
    let (path, query) = file.split_once('?').unwrap_or((file, ""));
    let stamp = query.strip_prefix("v=").unwrap_or_default();
    let item = Item {
        id: text(entry, "id")?,
        name: text(entry, "name")?,
        author: text(entry, "author").unwrap_or_default(),
        kind: text(entry, "kind").unwrap_or_default(),
        version: text(entry, "version").unwrap_or_default(),
        installs: entry["installs"].as_u64().unwrap_or(0),
        beta: false,
        what: text(entry, "description").unwrap_or_default(),
        link: String::new(),
        added: String::new(),
        native: None,
        wasm: Some(Wasm {
            path: path.to_owned(),
            stamp: stamp.to_owned(),
        }),
    };
    (safe_id(&item.id)
        && safe_path(path, "firmware/", ".wasm")
        && stamp.bytes().all(|b| b.is_ascii_alphanumeric()))
    .then_some(item)
}

fn merge(mut listed: Vec<Listed>, web: &[u8]) -> Vec<Item> {
    let entries: Vec<Value> = serde_json::from_slice(web).unwrap_or_default();
    let mut alone = Vec::new();
    for web in entries.iter().filter_map(read_web) {
        let stem = web
            .id
            .strip_suffix("-vibe")
            .or_else(|| web.id.strip_suffix("-native"))
            .unwrap_or(&web.id);
        let rules: [&dyn Fn(&Listed) -> bool; 3] =
            [&|l| l.play == web.id, &|l| l.item.id == stem, &|l| {
                normal(&l.item.name) == normal(&web.name)
            }];
        let at = rules
            .iter()
            .find_map(|rule| listed.iter().position(|l| l.item.wasm.is_none() && rule(l)));
        match at {
            Some(i) => {
                let item = &mut listed[i].item;
                item.wasm = web.wasm;
                if item.what.is_empty() {
                    item.what = web.what;
                }
                if !web.version.is_empty() {
                    item.version = web.version;
                }
            }
            None => alone.push(web),
        }
    }
    listed.into_iter().map(|l| l.item).chain(alone).collect()
}

impl Item {
    pub fn source(&self) -> Source {
        if self.wasm.is_some() {
            Source::Wasm
        } else {
            Source::Native
        }
    }

    pub fn url(&self) -> String {
        match (&self.wasm, &self.native) {
            (Some(wasm), _) if wasm.stamp.is_empty() => format!("{PLAYER}/{}", wasm.path),
            (Some(wasm), _) => format!("{PLAYER}/{}?v={}", wasm.path, wasm.stamp),
            (None, Some(native)) if safe_url(&native.pkg) => native.pkg.clone(),
            (None, Some(native)) => format!("{SITE}/{}", native.pkg),
            (None, None) => String::new(),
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
        installed.source != self.source()
            || installed.version != self.version
            || match (&self.wasm, &self.native) {
                (Some(wasm), _) => installed.stamp != wasm.stamp,
                (None, Some(native)) => installed.sha256 != native.sha256,
                (None, None) => false,
            }
    }
}

impl Catalog {
    pub fn parse(bytes: &[u8], web: &[u8]) -> Result<Self> {
        let value: Value = serde_json::from_slice(bytes).context("Read the Hub catalog")?;
        let entries = value["firmwares"]
            .as_array()
            .context("The Hub catalog has no firmwares")?;
        let listed = entries.iter().filter_map(Listed::read).collect();
        let mut items = merge(listed, web);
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
    let web = fs::read(dir(home).join("web.json")).unwrap_or_default();
    fs::read(dir(home).join("catalog.json"))
        .ok()
        .and_then(|bytes| Catalog::parse(&bytes, &web).ok())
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
                    source: match entry["kind"].as_str() {
                        Some("wasm") => Source::Wasm,
                        _ => Source::Native,
                    },
                    version: entry["version"].as_str()?.to_owned(),
                    sha256: entry["sha256"].as_str()?.to_owned(),
                    stamp: entry["stamp"].as_str().unwrap_or_default().to_owned(),
                },
            ))
        })
        .collect()
}

fn save_installed(home: &Path, all: BTreeMap<String, Installed>) -> Result<()> {
    let map: serde_json::Map<String, Value> = all
        .into_iter()
        .map(|(id, i)| {
            let entry = json!({
                "kind": i.source.name(), "version": i.version,
                "sha256": i.sha256, "stamp": i.stamp,
            });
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
    let [catalog, web] = catalog_urls();
    save_catalog(
        home,
        &fetch(&catalog, CATALOG_LIMIT)?,
        fetch(&web, CATALOG_LIMIT).ok(),
    )
}

#[cfg(target_arch = "wasm32")]
pub async fn refresh(home: &Path) -> Result<()> {
    let [catalog, _] = catalog_urls();
    let bytes = crate::web::fetch(&catalog, CATALOG_LIMIT).await?;
    save_catalog(home, &bytes, None)
}

fn catalog_urls() -> [String; 2] {
    [
        format!("{SITE}/catalog.json"),
        format!("{PLAYER}/firmware/index.json"),
    ]
}

fn save_catalog(home: &Path, bytes: &[u8], web: Option<Vec<u8>>) -> Result<()> {
    Catalog::parse(bytes, b"")?;
    if let Some(web) = web
        && serde_json::from_slice::<Vec<Value>>(&web).is_ok()
    {
        paths::replace(&dir(home).join("web.json"), &web)?;
    }
    paths::replace(&dir(home).join("catalog.json"), bytes)
}

fn verify(item: &Item, bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() as u64 <= PACKAGE_LIMIT,
        "{}: the download is over 64 MiB",
        item.id
    );
    if item.wasm.is_some() {
        ensure!(
            bytes.starts_with(b"\0asm"),
            "{}: the download is not a WASM module",
            item.id
        );
    } else if let Some(native) = &item.native {
        ensure!(
            bytes.len() as u64 == native.size,
            "{}: expected {} bytes, got {}",
            item.id,
            native.size,
            bytes.len()
        );
        ensure!(
            format!("{:x}", Sha256::digest(bytes)) == native.sha256,
            "{}: the download does not match the catalog's SHA-256",
            item.id
        );
    }
    catalog::check(bytes).with_context(|| format!("{} is not a usable package", item.id))
}

pub fn install(home: &Path, item: &Item, bytes: &[u8]) -> Result<PathBuf> {
    verify(item, bytes)?;
    let source = item.source();
    let path = file(home, &item.id, source);
    paths::replace(&path, bytes)?;
    let _ = fs::remove_file(file(home, &item.id, source.other()));
    let mut all = installed(home);
    all.insert(
        item.id.clone(),
        Installed {
            source,
            version: item.version.clone(),
            sha256: format!("{:x}", Sha256::digest(bytes)),
            stamp: item
                .wasm
                .as_ref()
                .map(|w| w.stamp.clone())
                .unwrap_or_default(),
        },
    );
    save_installed(home, all)?;
    Ok(path)
}

pub fn remove(home: &Path, id: &str) -> Result<()> {
    ensure!(safe_id(id), "{id} is not a firmware ID");
    for source in [Source::Wasm, Source::Native] {
        let path = file(home, id, source);
        if fs::metadata(&path).is_ok() {
            fs::remove_file(&path).with_context(|| format!("Remove {}", path.display()))?;
        }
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
        source: item.source().name(),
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
    use crate::firmware::fixtures;

    fn entry(id: &str, name: &str, play: &str, version: &str, bytes: &[u8]) -> Value {
        json!({
            "id": id, "name": name, "author": "x", "kind": "synth", "play": play,
            "version": version, "pkg": format!("fw/{id}.fwsc"), "devices": [FM1],
            "size": bytes.len(), "installs": 3,
            "sha256": format!("{:x}", Sha256::digest(bytes)),
        })
    }

    fn catalog_of(entries: Vec<Value>, web: Value) -> Catalog {
        let value = json!({ "license": {"attribution": "Hub"}, "firmwares": entries });
        Catalog::parse(value.to_string().as_bytes(), web.to_string().as_bytes()).unwrap()
    }

    fn web(id: &str, name: &str, stamp: &str) -> Value {
        json!({
            "id": id, "name": name, "version": "9", "installs": 1,
            "file": format!("firmware/{id}.wasm?v={stamp}"),
        })
    }

    #[test]
    fn hostile_catalog_entries_are_dropped() {
        let v1 = fixtures::SYNTH;
        let with = |id: &str, pkg: &str| {
            let mut e = entry(id, id, "", "1", v1);
            e["pkg"] = json!(pkg);
            e
        };
        let catalog = catalog_of(
            vec![
                with("ok", "fw/ok.fwsc"),
                with("../up", "fw/up.fwsc"),
                with("dots", "fw/../../x.fwsc"),
                with("plain", "http://example.com/x.fwsc"),
                with("rooted", "https:///etc/x.fwsc"),
                with("other", "fw/x.sh"),
            ],
            json!([
                web("../w", "W", "1"),
                {"id": "q", "name": "Q", "version": "1", "installs": 1, "file": "firmware/../q.wasm"},
            ]),
        );
        let ids: Vec<_> = catalog.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["ok"]);
    }

    #[test]
    fn web_builds_match_hub_entries_and_the_install_switches_source() {
        let home = std::env::temp_dir().join(format!("fm1-hub-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let (v1, v2) = (fixtures::SYNTH, fixtures::PLAIN);

        let native_only = catalog_of(vec![entry("synth", "Test Synth", "", "1", v1)], json!([]));
        let item = native_only.find("synth").unwrap();
        assert_eq!(item.source(), Source::Native);
        assert!(install(&home, item, v2).is_err());
        assert!(!file(&home, "synth", Source::Native).exists());
        let path = install(&home, item, v1).unwrap();
        let state = catalog::state(&home, &path, v1);
        assert!(native_only.updates(&installed(&home)).is_empty());

        let entries = vec![
            entry("synth", "Test Synth", "", "1", v1),
            entry(
                "drums",
                "Drum Box",
                "https://play.example/?fw=drumz",
                "1",
                v1,
            ),
            entry("pad", "Pad", "", "1", v1),
        ];
        let merged = catalog_of(
            entries,
            json!([
                web("synth-vibe", "Other Name", "1"),
                web("drumz", "Unrelated", "1"),
                web("pad-two", "P.A.D.", "1"),
                web("solo", "Solo", "1"),
            ]),
        );
        let has = |id: &str| merged.find(id).map(|i| (i.source(), i.native.is_some()));
        for id in ["synth", "drums", "pad"] {
            assert_eq!(has(id), Some((Source::Wasm, true)), "{id}");
        }
        assert_eq!(has("solo"), Some((Source::Wasm, false)));
        assert_eq!(merged.items.len(), 4);

        assert_eq!(merged.updates(&installed(&home)).len(), 1);
        let path = install(&home, merged.find("synth").unwrap(), v2).unwrap();
        assert_eq!(path, file(&home, "synth", Source::Wasm));
        assert!(!file(&home, "synth", Source::Native).exists());
        assert_eq!(catalog::state(&home, &path, v2), state);
        assert!(merged.updates(&installed(&home)).is_empty());

        let restamped = catalog_of(
            vec![entry("synth", "Test Synth", "", "1", v1)],
            json!([web("synth-vibe", "Test Synth", "2")]),
        );
        assert_eq!(restamped.updates(&installed(&home)).len(), 1);

        remove(&home, "synth").unwrap();
        assert!(!path.exists() && installed(&home).is_empty());
        fs::remove_dir_all(home).unwrap();
    }
}
