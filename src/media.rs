use std::{collections::BTreeMap, fs, io::Read, path::Path};

const CAP: usize = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 2048;

pub enum Entry {
    Folder,
    File(Vec<u8>),
}

#[derive(Default)]
pub struct Media {
    entries: BTreeMap<String, Entry>,
    remaining: usize,
}
impl Media {
    pub fn load() -> Self {
        let root = std::env::var_os("FM1_MEDIA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| crate::catalog::root().join("Media"));
        let mut media = Self {
            entries: BTreeMap::new(),
            remaining: CAP,
        };
        if root.is_dir() {
            media.entries.insert("local".into(), Entry::Folder);
            media.scan(&root, "local", 0);
        }
        media
    }
    fn scan(&mut self, root: &Path, key: &str, depth: usize) {
        if depth >= 8 {
            return;
        }
        let Ok(list) = fs::read_dir(root) else {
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
            let path = format!("{key}/{name}");
            if path.len() > 1023 {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                self.entries.insert(path.clone(), Entry::Folder);
                self.scan(&entry.path(), &path, depth + 1);
            } else if kind.is_file()
                && entry
                    .metadata()
                    .is_ok_and(|m| m.len() <= self.remaining as u64)
                && let Ok(file) = fs::File::open(entry.path())
            {
                let mut bytes = Vec::new();
                if file
                    .take(self.remaining as u64 + 1)
                    .read_to_end(&mut bytes)
                    .is_ok()
                    && bytes.len() <= self.remaining
                {
                    self.remaining -= bytes.len();
                    self.entries.insert(path, Entry::File(bytes));
                }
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
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.get(key)
    }
    pub fn list(&self, key: &str, skip: usize, cap: usize) -> Option<Vec<u8>> {
        if !matches!(self.get(key)?, Entry::Folder) {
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
                Entry::File(bytes) => files.push(format!("f\t{}\t{name}\n", bytes.len())),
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
