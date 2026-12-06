use crate::media::{Entry, Media};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    hash::{Hash, Hasher},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use wasmtime::{
    AsContext, AsContextMut, Caller, Config, Engine, Extern, ExternType, Linker, Memory, Module,
    SharedMemory, Store, StoreLimits, StoreLimitsBuilder, TypedFunc,
};

pub const WIDTH: usize = 480;
pub const HEIGHT: usize = 320;
pub const BLOCK: usize = 128;
const CALL_TICKS: u64 = 20;
const INIT_TICKS: u64 = 1000;
const MEMORY_LIMIT: usize = 512 * 1024 * 1024;
const FILE_LIMIT: usize = 16 * 1024 * 1024;
const STORE_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down,
    Move,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Pad { id: i32, down: bool, velocity: f32 },
    Key { id: i32, down: bool, velocity: f32 },
    Button { id: i32, down: bool },
    Encoder { id: i32, steps: f32 },
    Midi([u8; 3]),
    Touch { phase: Touch, x: i32, y: i32 },
    StageTouch { phase: Touch, x: i32, y: i32 },
    ShowStage(bool),
    SetParameter { index: i32, value: f32 },
    Save,
}

impl Input {
    pub fn midi(bytes: &[u8]) -> Self {
        let mut packed = [0; 3];
        for (to, from) in packed.iter_mut().zip(bytes) {
            *to = *from;
        }
        Self::Midi(packed)
    }

    fn event(self) -> Option<(i32, i32, i32, f32, i32)> {
        let touch = |kind, phase: Touch, position: i32| {
            let id = phase as i32;
            (kind, id, i32::from(phase != Touch::Up), position as f32, 0)
        };
        Some(match self {
            Self::Pad { id, down, velocity } => (1, id, i32::from(down), velocity, 0),
            Self::Key { id, down, velocity } => (2, id, i32::from(down), velocity, 0),
            Self::Button { id, down } => (3, id, i32::from(down), 0., 0),
            Self::Encoder { id, steps } => (4, id, 0, steps, 0),
            Self::Midi(bytes) => (
                5,
                0,
                0,
                0.,
                i32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]),
            ),
            Self::Touch { phase, x, y } => touch(16, phase, y * 512 + x),
            Self::StageTouch { phase, x, y } => touch(19, phase, y * 4096 + x),
            Self::ShowStage(on) => (19, if on { 8 } else { 9 }, 0, 0., 0),
            Self::Save => (18, 0, 0, 0., 0),
            Self::SetParameter { .. } => return None,
        })
    }
}

enum GuestMemory {
    Plain(Memory),
    Shared(SharedMemory),
}

impl GuestMemory {
    fn from_export(export: Extern) -> Option<Self> {
        match export {
            Extern::Memory(memory) => Some(Self::Plain(memory)),
            Extern::SharedMemory(memory) => Some(Self::Shared(memory)),
            _ => None,
        }
    }

    fn size(&self, store: impl AsContext) -> usize {
        match self {
            Self::Plain(memory) => memory.data_size(store),
            Self::Shared(memory) => memory.data_size(),
        }
    }

    fn read(&self, store: impl AsContext, at: usize, out: &mut [u8]) -> Option<()> {
        match self {
            Self::Plain(memory) => memory.read(store, at, out).ok(),
            Self::Shared(memory) => {
                let source = memory.data().get(at..at.checked_add(out.len())?)?;
                for (to, from) in out.iter_mut().zip(source) {
                    *to = shared_byte(from).load(std::sync::atomic::Ordering::Relaxed);
                }
                Some(())
            }
        }
    }

    fn write(&self, store: impl AsContextMut, at: usize, bytes: &[u8]) -> Option<()> {
        match self {
            Self::Plain(memory) => memory.write(store, at, bytes).ok(),
            Self::Shared(memory) => {
                let dest = memory.data().get(at..at.checked_add(bytes.len())?)?;
                for (to, from) in dest.iter().zip(bytes) {
                    shared_byte(to).store(*from, std::sync::atomic::Ordering::Relaxed);
                }
                Some(())
            }
        }
    }
}

fn shared_byte(cell: &std::cell::UnsafeCell<u8>) -> &std::sync::atomic::AtomicU8 {
    // SAFETY: wasm shared memory is only accessed atomically; each cell is a live, aligned byte
    // that the borrowed slice keeps allocated.
    unsafe { std::sync::atomic::AtomicU8::from_ptr(cell.get()) }
}
struct Host {
    limits: StoreLimits,
    media: Media,
    files: BTreeMap<String, Vec<u8>>,
    dir: PathBuf,
    dirty: bool,
    _lock: Option<fs::File>,
}
fn range(ptr: i32, size: usize) -> Option<Range<usize>> {
    let start = usize::try_from(ptr).ok()?;
    Some(start..start.checked_add(size)?)
}
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 120
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._- ".contains(&b))
}
fn file_call(
    mut caller: Caller<'_, Host>,
    op: i32,
    np: i32,
    nl: i32,
    dp: i32,
    len: i32,
) -> Option<i32> {
    let mem = GuestMemory::from_export(caller.get_export("memory")?)?;
    if (6..=9).contains(&op) {
        return media_call(caller, mem, op, np, nl, dp, len);
    }
    if !(0..=5).contains(&op) {
        return None;
    }
    let len = usize::try_from(len).ok()?.min(FILE_LIMIT);
    let data = range(dp, len)?;

    if op == 4 {
        let mut list = Vec::new();
        for key in caller.data().files.keys() {
            if list.len() + key.len() + 1 > len {
                break;
            }
            list.extend_from_slice(key.as_bytes());
            list.push(b'\n');
        }
        mem.write(&mut caller, data.start, &list)?;
        return Some(list.len() as i32);
    }
    let name_len = usize::try_from(nl).ok()?;
    let mut name_bytes = [0; 120];
    let name_bytes = name_bytes.get_mut(..name_len)?;
    mem.read(&caller, range(np, name_len)?.start, name_bytes)?;
    let name = std::str::from_utf8(name_bytes).ok()?.to_owned();
    if !valid_name(&name) {
        return None;
    }
    let old = caller.data().files.get(&name);
    match op {
        0 | 5 => {
            let offset = if op == 5 {
                {
                    let mut offset = [0; 4];
                    mem.read(&caller, data.start, &mut offset)?;
                    u32::from_le_bytes(offset) as usize
                }
            } else {
                0
            };
            let old = old?;
            let from = offset.min(old.len());
            let cut = old[from..old.len().min(from + len)].to_vec();
            mem.write(&mut caller, data.start, &cut)?;
            Some(cut.len() as i32)
        }
        1 => {
            let total: usize = caller.data().files.values().map(Vec::len).sum();
            if total - old.map_or(0, Vec::len) + len > STORE_LIMIT
                || (old.is_none() && caller.data().files.len() >= 1024)
            {
                return None;
            }
            let mut copy = vec![0; len];
            mem.read(&caller, data.start, &mut copy)?;
            caller.data_mut().files.insert(name, copy);
            caller.data_mut().dirty = true;
            Some(0)
        }
        2 => Some(old?.len() as i32),
        3 => {
            caller.data_mut().files.remove(&name)?;
            caller.data_mut().dirty = true;
            Some(0)
        }
        _ => None,
    }
}

fn media_call(
    mut caller: Caller<'_, Host>,
    mem: GuestMemory,
    op: i32,
    np: i32,
    nl: i32,
    dp: i32,
    len: i32,
) -> Option<i32> {
    let cap = usize::try_from(len).ok()?.min(FILE_LIMIT);
    let dst = range(dp, cap)?.start;
    if op == 6 {
        let bytes = caller.data().media.sources();
        if bytes.len() > cap {
            return Some(0);
        }
        mem.write(&mut caller, dst, bytes)?;
        return Some(bytes.len() as i32);
    }
    let mut name = [0; 1023];
    let path = name.get_mut(..usize::try_from(nl).ok()?)?;
    mem.read(&caller, range(np, path.len())?.start, path)?;
    let path = std::str::from_utf8(path).ok()?;
    let media = &caller.data().media;
    match op {
        7 => {
            let mut start = [0; 4];
            mem.read(&caller, dst, &mut start)?;
            let list = media.list(path, u32::from_le_bytes(start) as usize, cap)?;
            mem.write(&mut caller, dst, &list)?;
            Some(list.len() as i32)
        }
        8 => {
            if cap < 16 {
                return None;
            }
            let (kind, len) = match media.get(path)? {
                Entry::Folder => (2, 0),
                Entry::File(b) => (1, b.len() as u64),
            };
            let mut stat = [0; 16];
            stat[..8].copy_from_slice(&len.to_le_bytes());
            mem.write(&mut caller, dst, &stat)?;
            Some(kind)
        }
        9 => {
            let mut offset = [0; 8];
            mem.read(&caller, dst, &mut offset)?;
            let Entry::File(bytes) = media.get(path)? else {
                return None;
            };
            let from = u64::from_le_bytes(offset).min(bytes.len() as u64) as usize;
            let count = cap.min(bytes.len() - from);
            let chunk = bytes[from..from + count].to_vec();
            mem.write(&mut caller, dst, &chunk)?;
            Some(count as i32)
        }
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    pub index: i32,
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub value: f32,
}
struct Editor {
    params: Vec<Parameter>,
    get: TypedFunc<i32, f32>,
    set: TypedFunc<(i32, f32), ()>,
}
struct Stage {
    draw: TypedFunc<(), i32>,
    width: u32,
    height: u32,
    visible: bool,
}

type Compiled = ([u8; 32], Module);
static ENGINE: OnceLock<Engine> = OnceLock::new();
static MODULES: Mutex<VecDeque<Compiled>> = Mutex::new(VecDeque::new());

fn compile(bytes: &[u8]) -> Result<(Engine, Module)> {
    let engine = if let Some(engine) = ENGINE.get() {
        engine.clone()
    } else {
        let mut config = Config::default();
        config.epoch_interruption(true);
        let new = Engine::new(&config)?;
        ENGINE
            .get_or_init(|| {
                let ticker = new.clone();
                std::thread::spawn(move || {
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        ticker.increment_epoch();
                    }
                });
                new
            })
            .clone()
    };
    let key: [u8; 32] = Sha256::digest(bytes).into();
    {
        let mut cache = MODULES.lock().unwrap();
        if let Some(index) = cache.iter().position(|(id, _)| *id == key) {
            let entry = cache.remove(index).unwrap();
            let module = entry.1.clone();
            cache.push_back(entry);
            return Ok((engine, module));
        }
    }
    let module = load_or_compile(&engine, &key, bytes)?;
    for export in module.exports() {
        if let ExternType::Memory(mem) = export.ty() {
            let max_pages = (MEMORY_LIMIT / 65536) as u64;
            ensure!(
                mem.minimum() <= max_pages
                    && (!mem.is_shared() || mem.maximum().is_some_and(|n| n <= max_pages)),
                "Firmware memory exceeds 512 MiB"
            );
        }
    }
    let mut cache = MODULES.lock().unwrap();
    if cache.len() >= 4 {
        cache.pop_front();
    }
    cache.push_back((key, module.clone()));
    Ok((engine, module))
}

fn compiled_path(engine: &Engine, key: &[u8; 32]) -> PathBuf {
    let mut engine_hash = std::hash::DefaultHasher::new();
    engine
        .precompile_compatibility_hash()
        .hash(&mut engine_hash);
    let name: String = key.iter().map(|b| format!("{b:02x}")).collect();
    crate::catalog::root()
        .join("Compiled")
        .join(format!("{name}-{:016x}.cwasm", engine_hash.finish()))
}

fn load_or_compile(engine: &Engine, key: &[u8; 32], bytes: &[u8]) -> Result<Module> {
    let path = compiled_path(engine, key);
    if path.is_file() {
        // SAFETY: only `Module::serialize` for an engine with this compatibility hash writes this path.
        match unsafe { Module::deserialize_file(engine, &path) } {
            Ok(module) => return Ok(module),
            Err(_) => drop(fs::remove_file(&path)),
        }
    }
    let module = Module::new(engine, bytes).context("Invalid WebAssembly module")?;
    if let Ok(compiled) = module.serialize() {
        std::thread::spawn(move || {
            let staging = path.with_extension("partial");
            let written = path
                .parent()
                .is_some_and(|dir| fs::create_dir_all(dir).is_ok())
                && fs::write(&staging, compiled).is_ok()
                && fs::rename(&staging, &path).is_ok();
            if !written {
                let _ = fs::remove_file(staging);
            }
        });
    }
    Ok(module)
}

fn read_string(memory: &GuestMemory, store: &Store<Host>, ptr: u32) -> Option<String> {
    let mut bytes = [0; 96];
    let at = ptr as usize;
    let n = memory.size(store).checked_sub(at)?.min(bytes.len());
    memory.read(store, at, &mut bytes[..n])?;
    let end = bytes[..n].iter().position(|&b| b == 0)?;
    Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

impl Editor {
    fn detect(
        instance: wasmtime::Instance,
        store: &mut Store<Host>,
        memory: &GuestMemory,
    ) -> Result<Option<Self>> {
        let (Ok(count), Ok(info), Ok(get), Ok(set)) = (
            instance.get_typed_func::<(), i32>(&mut *store, "vibe_wasm_param_count"),
            instance.get_typed_func::<i32, i32>(&mut *store, "vibe_wasm_param_info"),
            instance.get_typed_func::<i32, f32>(&mut *store, "vibe_wasm_param_value"),
            instance.get_typed_func::<(i32, f32), ()>(&mut *store, "vibe_wasm_param_set"),
        ) else {
            return Ok(None);
        };
        let mut params = Vec::new();
        for index in 0..count.call(&mut *store, ())?.clamp(0, 256) {
            let ptr = info.call(&mut *store, index)?;
            let mut meta = [0; 16];
            if ptr <= 0 || memory.read(&*store, ptr as usize, &mut meta).is_none() {
                continue;
            }
            let word = |at| meta[at..at + 4].try_into().unwrap();
            let name = read_string(memory, store, u32::from_le_bytes(word(4)))
                .unwrap_or_else(|| format!("Parameter {}", index + 1));
            let min = f32::from_le_bytes(word(8));
            let max = f32::from_le_bytes(word(12));
            let value = get.call(&mut *store, index)?;
            if min.is_finite() && max.is_finite() && min <= max && value.is_finite() {
                params.push(Parameter {
                    index,
                    name,
                    min,
                    max,
                    value,
                });
            }
        }
        Ok((!params.is_empty()).then_some(Self { params, get, set }))
    }
}

impl Stage {
    fn detect(
        instance: wasmtime::Instance,
        store: &mut Store<Host>,
        memory: &GuestMemory,
    ) -> Result<Option<Self>> {
        let (Ok(info), Ok(draw)) = (
            instance.get_typed_func::<(), i32>(&mut *store, "vibe_wasm_stage_info"),
            instance.get_typed_func::<(), i32>(&mut *store, "vibe_wasm_stage_draw"),
        ) else {
            return Ok(None);
        };
        let ptr = info.call(&mut *store, ())?;
        let mut info = [0; 10];
        if ptr <= 0 || memory.read(&*store, ptr as usize, &mut info).is_none() || info[8] == 0 {
            return Ok(None);
        }
        let width = u16::from_le_bytes([info[0], info[1]]) as u32;
        let height = u16::from_le_bytes([info[2], info[3]]) as u32;
        Ok(
            (width > 0 && width <= 1280 && height > 0 && height <= 720).then_some(Self {
                draw,
                width,
                height,
                visible: false,
            }),
        )
    }
}

pub struct Picture {
    pub screen: Vec<u16>,
    pub link: Option<Vec<u16>>,
    pub stage: Option<Vec<u16>>,
}
pub struct Firmware {
    store: Store<Host>,
    memory: GuestMemory,
    audio: TypedFunc<(i32, i32), ()>,
    event: TypedFunc<(i32, i32, i32, f32, i32), ()>,
    draw: TypedFunc<(), i32>,
    mirror: Option<TypedFunc<(), i32>>,
    io: usize,
    link_serial: Option<u32>,
    editor: Option<Editor>,
    stage: Option<Stage>,
}
impl Firmware {
    pub fn boot(bytes: &[u8], dir: &Path, rate: u32) -> Result<Self> {
        let (engine, module) = compile(bytes)?;
        let limits = StoreLimitsBuilder::new()
            .memory_size(MEMORY_LIMIT)
            .instances(1)
            .memories(1)
            .table_elements(65536)
            .build();
        let lock = if dir.as_os_str().is_empty() {
            None
        } else {
            fs::create_dir_all(dir)?;
            let lock = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(dir.join(".lock"))?;
            lock.try_lock()
                .context("This firmware state is already open in another session")?;
            Some(lock)
        };
        let mut files = BTreeMap::new();
        let mut total = 0;
        if dir.is_dir() {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                let meta = entry.metadata()?;
                let len = meta.len() as usize;
                if entry.file_type()?.is_file()
                    && valid_name(&name)
                    && len <= FILE_LIMIT
                    && total + len <= STORE_LIMIT
                    && files.len() < 1024
                {
                    files.insert(name, fs::read(entry.path())?);
                    total += len;
                }
            }
        }
        let mut store = Store::new(
            &engine,
            Host {
                limits,
                media: if dir.as_os_str().is_empty() {
                    Media::default()
                } else {
                    Media::load()
                },
                files,
                dir: dir.into(),
                dirty: false,
                _lock: lock,
            },
        );
        store.limiter(|host| &mut host.limits);
        store.set_epoch_deadline(INIT_TICKS);
        let mut linker = Linker::new(&engine);
        linker.func_wrap("env", "vibe_host_log", |_: i32, _: i32| {})?;
        linker.func_wrap("env", "vibe_host_request", |_: i32| {})?;
        linker.func_wrap(
            "env",
            "vibe_host_store",
            |c: Caller<'_, Host>, op: i32, np: i32, nl: i32, dp: i32, len: i32| {
                file_call(c, op, np, nl, dp, len).unwrap_or(-1)
            },
        )?;
        let instance = linker
            .instantiate(&mut store, &module)
            .context("Could not instantiate VIBE firmware")?;
        let memory = GuestMemory::from_export(
            instance
                .get_export(&mut store, "memory")
                .context("Missing firmware memory")?,
        )
        .context("Invalid firmware memory export")?;
        let sdk = instance
            .get_typed_func::<(), i32>(&mut store, "vibe_sdk_version")?
            .call(&mut store, ())?;
        ensure!((1..=8).contains(&sdk), "Unsupported VIBE ABI {sdk}");
        instance
            .get_typed_func::<f32, ()>(&mut store, "vibe_wasm_init")?
            .call(&mut store, rate as f32)
            .context("Firmware initialization failed")?;
        let io = usize::try_from(
            instance
                .get_typed_func::<(), i32>(&mut store, "vibe_wasm_io")?
                .call(&mut store, ())?,
        )?;
        ensure!(
            io.checked_add(4096)
                .is_some_and(|end| end <= memory.size(&store)),
            "Invalid audio buffer"
        );
        let editor = Editor::detect(instance, &mut store, &memory)?;
        let stage = Stage::detect(instance, &mut store, &memory)?;
        Ok(Self {
            editor,
            stage,
            audio: instance.get_typed_func(&mut store, "vibe_wasm_audio")?,
            event: instance.get_typed_func(&mut store, "vibe_wasm_event")?,
            draw: instance.get_typed_func(&mut store, "vibe_wasm_draw")?,
            mirror: instance
                .get_typed_func(&mut store, "vibe_wasm_link_screen")
                .ok(),
            store,
            memory,
            io,
            link_serial: None,
        })
    }
    pub fn input(&mut self, input: Input) -> Result<()> {
        self.store.set_epoch_deadline(CALL_TICKS);
        if let Input::SetParameter { index, value } = input {
            if let Some(editor) = &self.editor
                && value.is_finite()
            {
                editor.set.call(&mut self.store, (index, value))?;
            }
            return Ok(());
        }
        if let Input::ShowStage(visible) = input
            && let Some(stage) = &mut self.stage
        {
            stage.visible = visible;
        }
        if let Some(event) = input.event() {
            self.event.call(&mut self.store, event)?;
        }
        Ok(())
    }
    pub fn audio(&mut self, out: &mut [[f32; 2]; BLOCK]) -> Result<()> {
        self.store.set_epoch_deadline(CALL_TICKS);
        self.audio.call(&mut self.store, (BLOCK as i32, 0))?;
        let mut data = [[0; BLOCK * 4]; 2];
        for (ch, buffer) in data.iter_mut().enumerate() {
            self.memory
                .read(&self.store, self.io + (ch + 1) * 256 * 4, buffer)
                .context("Invalid audio buffer")?;
        }
        for (i, frame) in out.iter_mut().enumerate() {
            for (ch, sample) in frame.iter_mut().enumerate() {
                let at = i * 4;
                let raw = f32::from_le_bytes(data[ch][at..at + 4].try_into()?);
                *sample = if raw.is_finite() {
                    raw.clamp(-1., 1.)
                } else {
                    0.
                };
            }
        }
        Ok(())
    }
    pub fn picture(&mut self) -> Result<Picture> {
        self.store.set_epoch_deadline(CALL_TICKS);
        let ptr = self.draw.call(&mut self.store, ())?;
        let screen = self.pixels(ptr, WIDTH * HEIGHT)?;
        let mut link = None;
        if let Some(read) = &self.mirror {
            let pos = read.call(&mut self.store, ())?;
            let mut bytes = [0; 8];
            self.memory
                .read(
                    &self.store,
                    range(pos, 8).context("Invalid Link descriptor")?.start,
                    &mut bytes,
                )
                .context("Invalid Link descriptor")?;
            let serial = u32::from_le_bytes(bytes[..4].try_into()?);
            let ptr = i32::from_le_bytes(bytes[4..].try_into()?);
            if ptr != 0 && self.link_serial != Some(serial) {
                link = Some(self.pixels(ptr, 240 * 240)?);
                self.link_serial = Some(serial);
            }
        }
        let stage = if let Some(stage) = &self.stage
            && stage.visible
        {
            self.store.set_epoch_deadline(CALL_TICKS);
            let ptr = stage.draw.call(&mut self.store, ())?;
            if ptr == 0 {
                None
            } else {
                Some(self.pixels(ptr, (stage.width * stage.height) as usize)?)
            }
        } else {
            None
        };
        Ok(Picture {
            screen,
            link,
            stage,
        })
    }
    fn pixels(&self, ptr: i32, n: usize) -> Result<Vec<u16>> {
        let mut data = vec![0; n * 2];
        self.memory
            .read(
                &self.store,
                range(ptr, n * 2)
                    .context("Invalid framebuffer address")?
                    .start,
                &mut data,
            )
            .context("Framebuffer exceeds memory")?;
        Ok(data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect())
    }
    pub fn stage_size(&self) -> Option<(u32, u32)> {
        self.stage.as_ref().map(|s| (s.width, s.height))
    }
    pub fn parameters(&mut self) -> Result<Vec<Parameter>> {
        let Some(editor) = &mut self.editor else {
            return Ok(Vec::new());
        };
        self.store.set_epoch_deadline(CALL_TICKS);
        for p in &mut editor.params {
            let value = editor.get.call(&mut self.store, p.index)?;
            if value.is_finite() {
                p.value = value;
            }
        }
        Ok(editor.params.clone())
    }
    pub fn save(&mut self) -> Result<()> {
        self.input(Input::Save)?;
        self.flush()
    }
    pub fn flush(&mut self) -> Result<()> {
        let host = self.store.data_mut();
        if !host.dirty || host.dir.as_os_str().is_empty() {
            return Ok(());
        }
        fs::create_dir_all(&host.dir)?;
        for (name, bytes) in &host.files {
            let path = host.dir.join(name);
            if fs::read(&path).is_ok_and(|old| old == *bytes) {
                continue;
            }
            let tmp = host.dir.join(".write");
            fs::write(&tmp, bytes)?;
            fs::rename(tmp, path)?;
        }
        for entry in fs::read_dir(&host.dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if valid_name(&name) && !host.files.contains_key(&name) && entry.file_type()?.is_file()
            {
                fs::remove_file(entry.path())?;
            }
        }
        host.dirty = false;
        Ok(())
    }
}

pub fn rgba(pixels: &[u16]) -> Vec<u8> {
    pixels
        .iter()
        .flat_map(|p| {
            let r = (p >> 11) as u8;
            let g = ((p >> 5) & 63) as u8;
            let b = (p & 31) as u8;
            [
                (r << 3) | (r >> 2),
                (g << 2) | (g >> 4),
                (b << 3) | (b >> 2),
                255,
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUEST: &str = r#"
        (module
          (import "env" "vibe_host_store" (func $store (param i32 i32 i32 i32 i32) (result i32)))
          (memory (export "memory") 8 8 shared)
          (data (i32.const 100) "preset")
          (data (i32.const 120) "sound")
          (func (export "vibe_sdk_version") (result i32) i32.const 8)
          (func (export "vibe_wasm_init") (param f32)
            i32.const 0 i32.const 100 i32.const 6 i32.const 128 i32.const 5 call $store drop)
          (func (export "vibe_wasm_io") (result i32) i32.const 1024)
          (func (export "vibe_wasm_event") (param i32 i32 i32 f32 i32)
            local.get 0 i32.const 18 i32.eq if
              i32.const 1 i32.const 100 i32.const 6 i32.const 120 i32.const 5 call $store drop
            end)
          (func (export "vibe_wasm_audio") (param i32 i32)
            i32.const 2048 f32.const 0.5 f32.store
            i32.const 3072 f32.const -0.25 f32.store)
          (func (export "vibe_wasm_draw") (result i32)
            i32.const 8192 i32.const 63488 i32.store16
            i32.const 8194 i32.const 128 i32.load8_u i32.store16
            i32.const 8192))
    "#;

    #[test]
    fn inputs_lower_to_the_vibe_event_abi() {
        let cases = [
            (
                Input::Pad {
                    id: 3,
                    down: true,
                    velocity: 0.8,
                },
                (1, 3, 1, 0.8, 0),
            ),
            (
                Input::Key {
                    id: 12,
                    down: false,
                    velocity: 0.,
                },
                (2, 12, 0, 0., 0),
            ),
            (Input::Button { id: 23, down: true }, (3, 23, 1, 0., 0)),
            (Input::Encoder { id: 6, steps: -2. }, (4, 6, 0, -2., 0)),
            (Input::midi(&[0x90, 60, 100]), (5, 0, 0, 0., 0x64_3c_90)),
            (Input::midi(&[0xf8]), (5, 0, 0, 0., 0xf8)),
            (
                Input::Touch {
                    phase: Touch::Up,
                    x: 5,
                    y: 2,
                },
                (16, 2, 0, 1029., 0),
            ),
            (
                Input::StageTouch {
                    phase: Touch::Move,
                    x: 7,
                    y: 1,
                },
                (19, 1, 1, 4103., 0),
            ),
            (Input::ShowStage(true), (19, 8, 0, 0., 0)),
            (Input::ShowStage(false), (19, 9, 0, 0., 0)),
            (Input::Save, (18, 0, 0, 0., 0)),
        ];
        for (input, event) in cases {
            assert_eq!(input.event(), Some(event), "{input:?}");
        }
        assert_eq!(
            Input::SetParameter {
                index: 0,
                value: 1.
            }
            .event(),
            None
        );
    }

    #[test]
    fn shared_memory_audio_frame_and_persistence() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("fm1-test-{}", std::process::id()));
        let bytes = wat::parse_str(GUEST)?;
        let mut fw = Firmware::boot(&bytes, &dir, 48000)?;
        let mut out = [[0.; 2]; BLOCK];
        fw.audio(&mut out)?;
        assert_eq!(out[0], [0.5, -0.25]);
        assert_eq!(&rgba(&fw.picture()?.screen)[..4], &[255, 0, 0, 255]);
        fw.save()?;
        drop(fw);
        let mut restored = Firmware::boot(&bytes, &dir, 48000)?;
        assert_eq!(restored.picture()?.screen[1], u16::from(b's'));
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
