use crate::fs;
use crate::{
    diag::{Diag, Event},
    hub,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use web_time::SystemTime;

const LATEST: &str = "https://api.github.com/repos/daives01/fm1-desktop/releases/latest";
const PAGE: &str = "https://github.com/daives01/fm1-desktop/releases/";
const LIMIT: u64 = 1024 * 1024;
const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

pub fn disabled() -> bool {
    std::env::var_os("FM1_NO_UPDATE_CHECK").is_some_and(|value| value == "1")
}

fn cache(home: &Path) -> PathBuf {
    home.join("Update.json")
}

fn parse(bytes: &[u8]) -> Result<Release> {
    let value: Value = serde_json::from_slice(bytes)?;
    let tag = value["tag_name"].as_str().context("No tag_name")?;
    let url = value["html_url"].as_str().context("No html_url")?;
    ensure!(url.starts_with(PAGE), "Unexpected release page {url}");
    let version = tag.trim_start_matches('v').to_owned();
    ensure!(triple(&version).is_some(), "Unexpected tag {tag}");
    Ok(Release {
        version,
        url: url.to_owned(),
    })
}

fn triple(version: &str) -> Option<[u64; 3]> {
    let core = version.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|part| part.parse().ok());
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

fn newer(latest: &str, running: &str) -> bool {
    matches!((triple(latest), triple(running)), (Some(a), Some(b)) if a > b)
}

fn fresh(home: &Path) -> bool {
    fs::metadata(cache(home))
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| SystemTime::now().duration_since(time).ok())
        .is_some_and(|age| age < MAX_AGE)
}

fn latest(home: &Path) -> Result<(Release, bool)> {
    if fresh(home)
        && let Ok(release) = fs::read(cache(home))
            .map_err(anyhow::Error::from)
            .and_then(|bytes| parse(&bytes))
    {
        return Ok((release, false));
    }
    let bytes = hub::fetch_with(
        LATEST,
        LIMIT,
        &["-H", "Accept: application/vnd.github+json"],
    )?;
    let release = parse(&bytes)?;
    let stored = json!({ "tag_name": format!("v{}", release.version), "html_url": release.url });
    fs::create_dir_all(home)?;
    fs::write(cache(home), stored.to_string()).context("Write the update cache")?;
    Ok((release, true))
}

pub fn check(home: &Path, running: &str, diag: &Diag) -> Option<Release> {
    let result = latest(home);
    let error = result.as_ref().err().map(|e| format!("{e:#}"));
    let release = result.as_ref().ok().map(|(release, _)| release);
    diag.emit(Event::Update {
        current: running,
        latest: release.map(|release| release.version.as_str()),
        fetched: result.as_ref().is_ok_and(|(_, fetched)| *fetched),
        error: error.as_deref(),
    });
    release
        .filter(|release| newer(&release.version, running))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_numerically_and_reads_the_release() {
        assert!(newer("0.10.0", "0.9.3"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("junk", "0.1.0"));
        let release = parse(
            br#"{"tag_name":"v0.2.0","html_url":"https://github.com/daives01/fm1-desktop/releases/tag/v0.2.0","body":"x"}"#,
        )
        .unwrap();
        assert_eq!(release.version, "0.2.0");
        assert!(parse(br#"{"tag_name":"v1.0.0","html_url":"https://evil.example/"}"#).is_err());
    }
}
