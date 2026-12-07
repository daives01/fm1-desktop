use crate::fs;
use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const MAX_ENTRIES: usize = 2048;
const MAX_DEPTH: usize = 8;

enum Entry {
    Folder,
    File { path: PathBuf, len: u64 },
}

#[derive(Default)]
pub struct Media {
    entries: BTreeMap<String, Entry>,
}

impl Media {
    pub fn index(root: &Path) -> Self {
        let mut media = Self::default();
        if fs::metadata(root).is_ok_and(|meta| meta.is_dir()) {
            media.entries.insert("local".into(), Entry::Folder);
            media.scan(root, "local", 0);
        }
        media
    }

    fn scan(&mut self, dir: &Path, key: &str, depth: usize) {
        if depth >= MAX_DEPTH {
            return;
        }
        let Ok(list) = fs::read_dir(dir) else {
            return;
        };
        for entry in list.flatten() {
            if self.entries.len() >= MAX_ENTRIES {
                break;
            }
            let Some(name) = entry.file_name().into_string().ok() else {
                continue;
            };
            if name.starts_with('.')
                || name.len() > 255
                || name.chars().any(|c| c.is_control() || c == '\\')
            {
                continue;
            }
            let key = format!("{key}/{name}");
            if key.len() > 1023 {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                self.entries.insert(key.clone(), Entry::Folder);
                self.scan(&entry.path(), &key, depth + 1);
            } else if kind.is_file()
                && let Ok(meta) = entry.metadata()
            {
                let path = entry.path();
                self.entries.insert(
                    key,
                    Entry::File {
                        path,
                        len: meta.len(),
                    },
                );
            }
        }
    }

    pub fn sources(&self) -> &'static [u8] {
        if self.entries.is_empty() {
            b""
        } else {
            b"local\t\tLocal media\n"
        }
    }

    pub fn stat(&self, key: &str) -> Option<Stat> {
        Some(match self.entries.get(key)? {
            Entry::Folder => Stat::Folder,
            Entry::File { len, .. } => Stat::File(*len),
        })
    }

    pub fn read(&self, key: &str, offset: u64, out: &mut [u8]) -> Option<usize> {
        let Entry::File { path, .. } = self.entries.get(key)? else {
            return None;
        };
        let mut file = fs::File::open(path).ok()?;
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut filled = 0;
        while filled < out.len() {
            match file.read(&mut out[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
        Some(filled)
    }

    pub fn list(&self, key: &str, skip: usize, cap: usize) -> Option<Vec<u8>> {
        if !matches!(self.entries.get(key)?, Entry::Folder) {
            return None;
        }
        let prefix = format!("{key}/");
        let mut folders = Vec::new();
        let mut files = Vec::new();
        for (path, item) in self.entries.range(prefix.clone()..) {
            let Some(name) = path.strip_prefix(&prefix) else {
                break;
            };
            if name.contains('/') {
                continue;
            }
            match item {
                Entry::Folder => folders.push(format!("d\t\t{name}\n")),
                Entry::File { len, .. } => files.push(format!("f\t{len}\t{name}\n")),
            }
        }
        let mut output = Vec::new();
        for line in folders.into_iter().chain(files).skip(skip) {
            if output.len() + line.len() > cap {
                break;
            }
            output.extend(line.as_bytes());
        }
        Some(output)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stat {
    Folder,
    File(u64),
}
