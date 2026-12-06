use crate::{
    diag::{Diag, Event},
    media::{Media, Stat},
};
use anyhow::{Context, Result};
use std::{
    collections::BTreeMap,
    fs,
    ops::Range,
    path::{Path, PathBuf},
};

const FILE_LIMIT: usize = 16 * 1024 * 1024;
const STORE_LIMIT: usize = 64 * 1024 * 1024;
const MOST_FILES: usize = 1024;
const LOG_LIMIT: usize = 1024;

pub trait GuestMemory {
    fn read(&self, at: usize, out: &mut [u8]) -> Option<()>;
    fn write(&mut self, at: usize, bytes: &[u8]) -> Option<()>;
}

impl GuestMemory for [u8] {
    fn read(&self, at: usize, out: &mut [u8]) -> Option<()> {
        out.copy_from_slice(self.get(at..at.checked_add(out.len())?)?);
        Some(())
    }

    fn write(&mut self, at: usize, bytes: &[u8]) -> Option<()> {
        self.get_mut(at..at.checked_add(bytes.len())?)?
            .copy_from_slice(bytes);
        Some(())
    }
}

impl<T: GuestMemory + ?Sized> GuestMemory for &mut T {
    fn read(&self, at: usize, out: &mut [u8]) -> Option<()> {
        (**self).read(at, out)
    }

    fn write(&mut self, at: usize, bytes: &[u8]) -> Option<()> {
        (**self).write(at, bytes)
    }
}

pub struct Host {
    files: Files,
    media: Media,
    diag: Diag,
}

impl Host {
    pub fn new(files: Files, media: Media) -> Self {
        Self {
            files,
            media,
            diag: Diag::default(),
        }
    }

    pub fn detached() -> Self {
        Self::new(Files::default(), Media::default())
    }

    pub fn with_diag(mut self, diag: Diag) -> Self {
        self.diag = diag;
        self
    }

    pub fn diag(&self) -> &Diag {
        &self.diag
    }

    pub fn dir(&self) -> Option<&Path> {
        self.files.dir.as_deref()
    }

    pub fn log(&mut self, memory: &(impl GuestMemory + ?Sized), ptr: i32, len: i32) {
        if !self.diag.on() {
            return;
        }
        let len = usize::try_from(len).unwrap_or(0).min(LOG_LIMIT);
        let mut bytes = vec![0; len];
        if let Some(at) = range(ptr, len)
            && memory.read(at.start, &mut bytes).is_some()
        {
            let text = String::from_utf8_lossy(&bytes);
            self.diag.emit(Event::Log(text.trim_end()));
        }
    }

    pub fn store(
        &mut self,
        memory: &mut (impl GuestMemory + ?Sized),
        op: i32,
        name: (i32, i32),
        data: (i32, i32),
    ) -> i32 {
        let result = if (6..=9).contains(&op) {
            self.media_op(memory, op, name, data)
        } else {
            self.files_op(memory, op, name, data)
        };
        let result = result.unwrap_or(-1);
        if self.diag.on() && matches!(op, 1 | 3) {
            self.report(memory, op, name, data.1, result);
        }
        result
    }

    fn report(
        &self,
        memory: &(impl GuestMemory + ?Sized),
        op: i32,
        (np, nl): (i32, i32),
        len: i32,
        result: i32,
    ) {
        let mut name = vec![0; usize::try_from(nl).unwrap_or(0).min(120)];
        if range(np, name.len()).is_none_or(|at| memory.read(at.start, &mut name).is_none()) {
            name.clear();
        }
        let (op, bytes) = match (op, result) {
            (1, 0) => ("write", len),
            (1, _) => ("write_refused", len),
            (_, 0) => ("delete", 0),
            _ => ("delete_missing", 0),
        };
        self.diag.emit(Event::Store {
            op,
            name: &String::from_utf8_lossy(&name),
            bytes: usize::try_from(bytes).unwrap_or(0),
        });
    }

    pub fn flush(&mut self) -> Result<()> {
        self.files.flush()
    }

    fn files_op(
        &mut self,
        memory: &mut (impl GuestMemory + ?Sized),
        op: i32,
        (np, nl): (i32, i32),
        (dp, len): (i32, i32),
    ) -> Option<i32> {
        let len = usize::try_from(len).ok()?.min(FILE_LIMIT);
        let data = range(dp, len)?;
        let files = &mut self.files;
        if op == 4 {
            let mut list = Vec::new();
            for key in files.files.keys() {
                if list.len() + key.len() + 1 > len {
                    break;
                }
                list.extend_from_slice(key.as_bytes());
                list.push(b'\n');
            }
            memory.write(data.start, &list)?;
            return Some(list.len() as i32);
        }
        let name_len = usize::try_from(nl).ok()?;
        let mut name = [0; 120];
        let name = name.get_mut(..name_len)?;
        memory.read(range(np, name_len)?.start, name)?;
        let name = std::str::from_utf8(name).ok()?;
        if !valid_name(name) {
            return None;
        }
        let old = files.files.get(name);
        match op {
            0 | 5 => {
                let offset = if op == 5 {
                    let mut offset = [0; 4];
                    memory.read(data.start, &mut offset)?;
                    u32::from_le_bytes(offset) as usize
                } else {
                    0
                };
                let old = old?;
                let from = offset.min(old.len());
                let cut = &old[from..old.len().min(from + len)];
                memory.write(data.start, cut)?;
                Some(cut.len() as i32)
            }
            1 => {
                let total: usize = files.files.values().map(Vec::len).sum();
                if total - old.map_or(0, Vec::len) + len > STORE_LIMIT
                    || (old.is_none() && files.files.len() >= MOST_FILES)
                {
                    return None;
                }
                let mut copy = vec![0; len];
                memory.read(data.start, &mut copy)?;
                files.files.insert(name.to_owned(), copy);
                files.dirty = true;
                Some(0)
            }
            2 => Some(old?.len() as i32),
            3 => {
                files.files.remove(name)?;
                files.dirty = true;
                Some(0)
            }
            _ => None,
        }
    }

    fn media_op(
        &self,
        memory: &mut (impl GuestMemory + ?Sized),
        op: i32,
        (np, nl): (i32, i32),
        (dp, len): (i32, i32),
    ) -> Option<i32> {
        let cap = usize::try_from(len).ok()?.min(FILE_LIMIT);
        let dst = range(dp, cap)?.start;
        if op == 6 {
            let bytes = self.media.sources();
            if bytes.len() > cap {
                return Some(0);
            }
            memory.write(dst, bytes)?;
            return Some(bytes.len() as i32);
        }
        let mut name = [0; 1023];
        let path = name.get_mut(..usize::try_from(nl).ok()?)?;
        memory.read(range(np, path.len())?.start, path)?;
        let path = std::str::from_utf8(path).ok()?;
        match op {
            7 => {
                let mut start = [0; 4];
                memory.read(dst, &mut start)?;
                let list = self
                    .media
                    .list(path, u32::from_le_bytes(start) as usize, cap)?;
                memory.write(dst, &list)?;
                Some(list.len() as i32)
            }
            8 => {
                if cap < 16 {
                    return None;
                }
                let (kind, len) = match self.media.stat(path)? {
                    Stat::Folder => (2, 0),
                    Stat::File(len) => (1, len),
                };
                let mut stat = [0; 16];
                stat[..8].copy_from_slice(&len.to_le_bytes());
                memory.write(dst, &stat)?;
                Some(kind)
            }
            9 => {
                let mut offset = [0; 8];
                memory.read(dst, &mut offset)?;
                let mut chunk = vec![0; cap];
                let count = self
                    .media
                    .read(path, u64::from_le_bytes(offset), &mut chunk)?;
                memory.write(dst, &chunk[..count])?;
                Some(count as i32)
            }
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Files {
    files: BTreeMap<String, Vec<u8>>,
    dir: Option<PathBuf>,
    dirty: bool,
    _lock: Option<fs::File>,
}

impl Files {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join(".lock"))?;
        lock.try_lock()
            .context("This firmware state is already open in another session")?;
        let mut files = BTreeMap::new();
        let mut total = 0;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let Some(name) = from_disk(&entry.file_name().to_string_lossy()) else {
                continue;
            };
            let len = entry.metadata()?.len() as usize;
            if entry.file_type()?.is_file()
                && len <= FILE_LIMIT
                && total + len <= STORE_LIMIT
                && files.len() < MOST_FILES
            {
                files.insert(name, fs::read(entry.path())?);
                total += len;
            }
        }
        Ok(Self {
            files,
            dir: Some(dir.into()),
            dirty: false,
            _lock: Some(lock),
        })
    }

    fn flush(&mut self) -> Result<()> {
        let Some(dir) = self.dir.as_ref().filter(|_| self.dirty) else {
            return Ok(());
        };
        fs::create_dir_all(dir)?;
        for (name, bytes) in &self.files {
            let path = dir.join(on_disk(name));
            if fs::read(&path).is_ok_and(|old| old == *bytes) {
                continue;
            }
            let tmp = dir.join(".write");
            fs::write(&tmp, bytes)?;
            fs::rename(tmp, path)?;
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = from_disk(&entry.file_name().to_string_lossy());
            if name.is_some_and(|name| !self.files.contains_key(&name))
                && entry.file_type()?.is_file()
            {
                fs::remove_file(entry.path())?;
            }
        }
        self.dirty = false;
        Ok(())
    }
}

fn range(ptr: i32, size: usize) -> Option<Range<usize>> {
    let start = usize::try_from(ptr).ok()?;
    Some(start..start.checked_add(size)?)
}

fn valid_name(name: &str) -> bool {
    name.len() <= 120
        && name.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._- ".contains(&b))
        })
}

fn on_disk(name: &str) -> String {
    name.replace('/', "%2F")
}

fn from_disk(file: &str) -> Option<String> {
    let name = file.replace("%2F", "/");
    (valid_name(&name) && on_disk(&name) == file).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Guest(Vec<u8>);

    impl Guest {
        fn put(&mut self, at: usize, bytes: &[u8]) -> (i32, i32) {
            self.0[at..at + bytes.len()].copy_from_slice(bytes);
            (at as i32, bytes.len() as i32)
        }

        fn get(&self, at: usize, len: i32) -> &[u8] {
            &self.0[at..at + len as usize]
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fm1-host-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn store_ops_are_scoped_bounded_and_persist_on_flush() -> Result<()> {
        let dir = temp("store");
        let mut host = Host::new(Files::open(&dir)?, Media::default());
        let mut g = Guest(vec![0; 4096]);
        let song = g.put(0, b"song.txt");
        let body = g.put(100, b"hello world");
        let mut op = |g: &mut Guest, op, name, data| host.store(&mut g.0[..], op, name, data);

        assert_eq!(op(&mut g, 1, song, body), 0);
        assert_eq!(op(&mut g, 2, song, (0, 0)), 11);
        assert_eq!(op(&mut g, 0, song, (200, 5)), 5);
        assert_eq!(g.get(200, 5), b"hello");
        g.put(300, &6u32.to_le_bytes());
        assert_eq!(op(&mut g, 5, song, (300, 64)), 5);
        assert_eq!(g.get(300, 5), b"world");
        assert_eq!(op(&mut g, 4, (0, 0), (400, 64)), 9);
        assert_eq!(g.get(400, 9), b"song.txt\n");
        assert_eq!(op(&mut g, 4, (0, 0), (400, 3)), 0);

        for name in [&b".lock"[..], b"../up", b"a//b", b"/a", b"a/.b", b""] {
            let name = g.put(500, name);
            assert_eq!(op(&mut g, 1, name, body), -1, "{name:?}");
        }
        assert_eq!(op(&mut g, 1, song, (4000, 200)), -1);
        assert_eq!(op(&mut g, 0, (-1, 4), (200, 5)), -1);
        assert_eq!(op(&mut g, 10, song, body), -1);

        let gone = g.put(600, b"gone");
        assert_eq!(op(&mut g, 1, gone, body), 0);
        host.flush()?;
        assert_eq!(fs::read(dir.join("gone"))?, b"hello world");
        assert_eq!(host.store(&mut g.0[..], 3, gone, (0, 0)), 0);
        assert_eq!(host.store(&mut g.0[..], 3, gone, (0, 0)), -1);
        host.flush()?;
        assert!(!dir.join("gone").exists());

        let sector = g.put(700, b"nor/9f");
        assert_eq!(host.store(&mut g.0[..], 1, sector, body), 0);
        host.flush()?;
        assert_eq!(fs::read(dir.join("nor%2F9f"))?, b"hello world");
        drop(host);

        let mut reopened = Host::new(Files::open(&dir)?, Media::default());
        assert_eq!(reopened.store(&mut g.0[..], 2, song, (0, 0)), 11);
        assert_eq!(reopened.store(&mut g.0[..], 2, sector, (0, 0)), 11);
        drop(reopened);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn media_ops_list_stat_and_read_the_local_folder() -> Result<()> {
        let root = temp("media");
        fs::create_dir_all(root.join("a/c"))?;
        fs::write(root.join("a/b.txt"), b"abcdef")?;
        fs::write(root.join("a/.hidden"), b"x")?;
        let mut host = Host::new(Files::default(), Media::index(&root));
        let mut g = Guest(vec![0; 4096]);

        let n = host.store(&mut g.0[..], 6, (0, 0), (100, 64));
        assert_eq!(g.get(100, n), b"local\t\tLocal media\n");

        let folder = g.put(0, b"local/a");
        g.put(100, &0u32.to_le_bytes());
        let n = host.store(&mut g.0[..], 7, folder, (100, 256));
        assert_eq!(g.get(100, n), b"d\t\tc\nf\t6\tb.txt\n");

        let file = g.put(0, b"local/a/b.txt");
        assert_eq!(host.store(&mut g.0[..], 8, file, (100, 16)), 1);
        assert_eq!(g.get(100, 8), 6u64.to_le_bytes());
        assert_eq!(host.store(&mut g.0[..], 8, folder, (100, 16)), 2);

        g.put(100, &2u64.to_le_bytes());
        assert_eq!(host.store(&mut g.0[..], 9, file, (100, 3)), 3);
        assert_eq!(g.get(100, 3), b"cde");

        let missing = g.put(0, b"local/a/.hidden");
        assert_eq!(host.store(&mut g.0[..], 9, missing, (100, 3)), -1);
        assert_eq!(
            Host::detached().store(&mut g.0[..], 6, (0, 0), (100, 64)),
            0
        );
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
