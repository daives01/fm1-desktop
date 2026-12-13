use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    io::{self, ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    rc::Rc,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure, prelude::wasm_bindgen};
use web_time::SystemTime;

#[wasm_bindgen(module = "/src/web/store.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn load_all() -> Result<JsValue, JsValue>;
    fn watch(flush: &js_sys::Function) -> bool;
    fn schedule(delay: u32);
    fn commit(changes: &js_sys::Array) -> js_sys::Promise;
    fn warning(message: &str);
}

struct Node {
    bytes: Rc<RefCell<Vec<u8>>>,
    modified: SystemTime,
}

#[derive(Default)]
struct Disk {
    files: BTreeMap<PathBuf, Node>,
    dirs: BTreeSet<PathBuf>,
    dirty: BTreeSet<PathBuf>,
    writable: bool,
}

thread_local! {
    static DISK: RefCell<Disk> = RefCell::default();
}

fn with<T>(f: impl FnOnce(&mut Disk) -> T) -> T {
    DISK.with(|disk| f(&mut disk.borrow_mut()))
}

pub fn writable() -> bool {
    with(|disk| disk.writable)
}

fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::from("/");
    for part in path.components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::ParentDir => {
                out.pop();
            }
            _ => {}
        }
    }
    out
}

fn missing(path: &Path) -> io::Error {
    io::Error::new(ErrorKind::NotFound, format!("{} not found", path.display()))
}

fn to_millis(time: SystemTime) -> f64 {
    time.duration_since(web_time::UNIX_EPOCH)
        .map_or(0., |d| d.as_secs_f64() * 1000.)
}

impl Disk {
    fn add_dirs(&mut self, path: &Path) {
        for dir in path.ancestors() {
            if !self.dirs.insert(dir.to_path_buf()) {
                break;
            }
        }
    }

    fn touch(&mut self, path: PathBuf) {
        if !self.writable || path.extension().is_some_and(|ext| ext == "wav") {
            return;
        }
        if self.dirty.is_empty() {
            schedule(250);
        }
        self.dirty.insert(path);
    }

    fn store(&mut self, path: PathBuf, bytes: Vec<u8>) {
        if let Some(parent) = path.parent() {
            self.add_dirs(parent);
        }
        self.files.insert(
            path.clone(),
            Node {
                bytes: Rc::new(RefCell::new(bytes)),
                modified: SystemTime::now(),
            },
        );
        self.touch(path);
    }
}

fn persist() {
    let changes = js_sys::Array::new();
    let dirty = with(|disk| {
        for path in &disk.dirty {
            let entry = js_sys::Array::of1(&JsValue::from_str(&path.to_string_lossy()));
            if let Some(node) = disk.files.get(path) {
                entry.push(&js_sys::Uint8Array::from(node.bytes.borrow().as_slice()));
                entry.push(&to_millis(node.modified).into());
            }
            changes.push(&entry);
        }
        std::mem::take(&mut disk.dirty)
    });
    if dirty.is_empty() {
        return;
    }
    let result = commit(&changes);
    wasm_bindgen_futures::spawn_local(async move {
        match wasm_bindgen_futures::JsFuture::from(result).await {
            Ok(_) if with(|disk| disk.dirty.is_empty()) => warning(""),
            Ok(_) => (),
            Err(error) => {
                with(|disk| {
                    if disk.dirty.is_empty() {
                        schedule(3000);
                    }
                    disk.dirty.extend(dirty);
                });
                warning(&format!(
                    "Changes are unsaved. Retrying… {}",
                    super::js_error(error)
                ));
            }
        }
    });
}

pub async fn load() {
    let entries = match load_all().await {
        Ok(entries) => entries,
        Err(error) => {
            warning(&format!(
                "Temporary session. Could not load browser storage. {}",
                super::js_error(error)
            ));
            return;
        }
    };
    let flush = Closure::wrap(Box::new(persist) as Box<dyn Fn()>);
    let writable = watch(flush.as_ref().unchecked_ref());
    if writable {
        flush.forget();
    }
    let entries: js_sys::Array = entries.unchecked_into();
    with(|disk| {
        disk.writable = writable;
        for entry in entries.iter() {
            let entry: js_sys::Array = entry.unchecked_into();
            let Some(key) = entry.get(0).as_string() else {
                continue;
            };
            let bytes = js_sys::Uint8Array::new(&entry.get(1)).to_vec();
            let millis = entry.get(2).as_f64().unwrap_or(0.);
            let path = PathBuf::from(key);
            if let Some(parent) = path.parent() {
                disk.add_dirs(parent);
            }
            disk.files.insert(
                path,
                Node {
                    bytes: Rc::new(RefCell::new(bytes)),
                    modified: web_time::UNIX_EPOCH
                        + std::time::Duration::from_secs_f64(millis / 1000.),
                },
            );
        }
    });
}

pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = clean(path.as_ref());
    with(|disk| {
        disk.files
            .get(&path)
            .map(|node| node.bytes.borrow().clone())
            .ok_or_else(|| missing(&path))
    })
}

pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let path = clean(path.as_ref());
    with(|disk| disk.store(path, bytes.as_ref().to_vec()));
    Ok(())
}

pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    with(|disk| disk.add_dirs(&clean(path.as_ref())));
    Ok(())
}

pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    let path = clean(path.as_ref());
    with(|disk| {
        disk.files.remove(&path).ok_or_else(|| missing(&path))?;
        disk.touch(path);
        Ok(())
    })
}

pub fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = clean(path.as_ref());
    with(|disk| {
        let gone: Vec<_> = disk
            .files
            .keys()
            .filter(|p| p.starts_with(&path))
            .cloned()
            .collect();
        for file in gone {
            disk.files.remove(&file);
            disk.touch(file);
        }
        disk.dirs.retain(|d| !d.starts_with(&path));
        Ok(())
    })
}

pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (clean(from.as_ref()), clean(to.as_ref()));
    with(|disk| {
        let node = disk.files.remove(&from).ok_or_else(|| missing(&from))?;
        disk.touch(from);
        let bytes = node.bytes.borrow().clone();
        disk.store(to, bytes);
        Ok(())
    })
}

#[derive(Clone, Copy)]
pub struct FileType(bool);

impl FileType {
    pub fn is_file(self) -> bool {
        self.0
    }

    pub fn is_dir(self) -> bool {
        !self.0
    }
}

#[derive(Clone)]
pub struct Metadata {
    len: u64,
    file: bool,
    modified: SystemTime,
}

impl Metadata {
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_file(&self) -> bool {
        self.file
    }

    pub fn is_dir(&self) -> bool {
        !self.file
    }

    pub fn file_type(&self) -> FileType {
        FileType(self.file)
    }

    pub fn modified(&self) -> io::Result<SystemTime> {
        Ok(self.modified)
    }
}

pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    let path = clean(path.as_ref());
    with(|disk| {
        if let Some(node) = disk.files.get(&path) {
            Ok(Metadata {
                len: node.bytes.borrow().len() as u64,
                file: true,
                modified: node.modified,
            })
        } else if disk.dirs.contains(&path) {
            Ok(Metadata {
                len: 0,
                file: false,
                modified: SystemTime::now(),
            })
        } else {
            Err(missing(&path))
        }
    })
}

pub struct DirEntry {
    path: PathBuf,
    meta: Metadata,
}

impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }

    pub fn file_name(&self) -> OsString {
        self.path.file_name().unwrap_or_default().to_owned()
    }

    pub fn metadata(&self) -> io::Result<Metadata> {
        Ok(self.meta.clone())
    }

    pub fn file_type(&self) -> io::Result<FileType> {
        Ok(self.meta.file_type())
    }
}

pub fn read_dir(path: impl AsRef<Path>) -> io::Result<std::vec::IntoIter<io::Result<DirEntry>>> {
    let path = clean(path.as_ref());
    with(|disk| {
        if !disk.dirs.contains(&path) {
            return Err(missing(&path));
        }
        let child = |p: &PathBuf| p.parent() == Some(path.as_path());
        let dirs = disk.dirs.iter().filter(|p| child(p)).map(|p| DirEntry {
            path: p.clone(),
            meta: Metadata {
                len: 0,
                file: false,
                modified: SystemTime::now(),
            },
        });
        let files = disk
            .files
            .iter()
            .filter(|(p, _)| child(p))
            .map(|(p, node)| DirEntry {
                path: p.clone(),
                meta: Metadata {
                    len: node.bytes.borrow().len() as u64,
                    file: true,
                    modified: node.modified,
                },
            });
        Ok(dirs.chain(files).map(Ok).collect::<Vec<_>>().into_iter())
    })
}

pub struct File {
    path: PathBuf,
    bytes: Rc<RefCell<Vec<u8>>>,
    at: usize,
    append: bool,
}

// SAFETY: wasm32-unknown-unknown is built without atomics, so the page has one thread and a
// file never leaves it.
unsafe impl Send for File {}

impl File {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        OpenOptions::new().read(true).open(path)
    }

    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
    }

    pub fn metadata(&self) -> io::Result<Metadata> {
        metadata(&self.path)
    }

    pub fn try_lock(&self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for File {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let bytes = self.bytes.borrow();
        let rest = bytes.get(self.at..).unwrap_or_default();
        let n = rest.len().min(out.len());
        out[..n].copy_from_slice(&rest[..n]);
        self.at += n;
        Ok(n)
    }
}

impl Seek for File {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let len = self.bytes.borrow().len() as i64;
        let at = match to {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::End(n) => len + n,
            SeekFrom::Current(n) => self.at as i64 + n,
        };
        self.at = usize::try_from(at).map_err(|_| io::Error::from(ErrorKind::InvalidInput))?;
        Ok(self.at as u64)
    }
}

impl Write for File {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut bytes = self.bytes.borrow_mut();
        if self.append {
            self.at = bytes.len();
        }
        let end = self.at + data.len();
        if bytes.len() < end {
            bytes.resize(end, 0);
        }
        bytes[self.at..end].copy_from_slice(data);
        self.at = end;
        drop(bytes);
        with(|disk| {
            if let Some(node) = disk.files.get_mut(&self.path) {
                node.modified = SystemTime::now();
            }
            disk.touch(self.path.clone());
        });
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
pub struct OpenOptions {
    create: bool,
    truncate: bool,
    append: bool,
}

impl OpenOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn read(&mut self, _: bool) -> &mut Self {
        self
    }

    pub fn write(&mut self, _: bool) -> &mut Self {
        self
    }

    pub fn create(&mut self, on: bool) -> &mut Self {
        self.create = on;
        self
    }

    pub fn truncate(&mut self, on: bool) -> &mut Self {
        self.truncate = on;
        self
    }

    pub fn append(&mut self, on: bool) -> &mut Self {
        self.append = on;
        self
    }

    pub fn open(&self, path: impl AsRef<Path>) -> io::Result<File> {
        let path = clean(path.as_ref());
        with(|disk| {
            let bytes = match disk.files.get(&path).map(|node| node.bytes.clone()) {
                Some(bytes) => {
                    if self.truncate {
                        bytes.borrow_mut().clear();
                        disk.touch(path.clone());
                    }
                    bytes
                }
                None if self.create => {
                    disk.store(path.clone(), Vec::new());
                    disk.files[&path].bytes.clone()
                }
                None => return Err(missing(&path)),
            };
            Ok(File {
                path,
                bytes,
                at: 0,
                append: self.append,
            })
        })
    }
}
