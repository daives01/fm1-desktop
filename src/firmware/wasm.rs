use super::{
    Guest,
    abi::{Export, Ty, Val},
    host::{GuestMemory, Host},
};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    cell::UnsafeCell,
    collections::VecDeque,
    fs,
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU8, Ordering::Relaxed},
    },
    time::Duration,
};
use wasmtime::{
    Caller, Config, Engine, Extern, ExternType, Func, Linker, Memory, Module, SharedMemory, Store,
    StoreLimits, StoreLimitsBuilder, Trap, ValType, WasmBacktrace,
};

const TICK: Duration = Duration::from_millis(5);
const CALL_TICKS: u64 = 20;
const INIT_TICKS: u64 = 1000;
const MEMORY_LIMIT: usize = 512 * 1024 * 1024;
const CACHED_MODULES: usize = 4;

struct Data {
    limits: StoreLimits,
    host: Host,
}

enum Linear {
    Plain(Memory),
    Shared(SharedMemory),
}

struct Shared<'a>(&'a [UnsafeCell<u8>]);

impl Shared<'_> {
    fn bytes(&self, at: usize, len: usize) -> Option<impl Iterator<Item = &AtomicU8>> {
        let cells = self.0.get(at..at.checked_add(len)?)?;
        // SAFETY: wasm shared memory is only accessed atomically; each cell is a live, aligned
        // byte that the borrowed slice keeps allocated.
        Some(
            cells
                .iter()
                .map(|cell| unsafe { AtomicU8::from_ptr(cell.get()) }),
        )
    }
}

impl GuestMemory for Shared<'_> {
    fn read(&self, at: usize, out: &mut [u8]) -> Option<()> {
        let len = out.len();
        for (to, from) in out.iter_mut().zip(self.bytes(at, len)?) {
            *to = from.load(Relaxed);
        }
        Some(())
    }

    fn write(&mut self, at: usize, bytes: &[u8]) -> Option<()> {
        for (to, from) in self.bytes(at, bytes.len())?.zip(bytes) {
            to.store(*from, Relaxed);
        }
        Some(())
    }
}

pub struct Wasm {
    store: Store<Data>,
    memory: Linear,
    exports: [Option<Func>; Export::ALL.len()],
}

impl Wasm {
    pub fn instantiate(bytes: &[u8], host: Host) -> Result<Self> {
        let (engine, module) = compile(bytes)?;
        let limits = StoreLimitsBuilder::new()
            .memory_size(MEMORY_LIMIT)
            .instances(1)
            .memories(1)
            .table_elements(65536)
            .build();
        let mut store = Store::new(&engine, Data { limits, host });
        store.limiter(|data| &mut data.limits);
        store.set_epoch_deadline(INIT_TICKS);
        let mut linker = Linker::new(&engine);
        linker.func_wrap(
            "env",
            "vibe_host_log",
            |mut caller: Caller<'_, Data>, ptr: i32, len: i32| {
                with_memory(&mut caller, |host, memory| host.log(memory, ptr, len));
            },
        )?;
        linker.func_wrap("env", "vibe_host_request", |_: i32| {})?;
        linker.func_wrap(
            "env",
            "vibe_host_store",
            |mut caller: Caller<'_, Data>, op: i32, np: i32, nl: i32, dp: i32, len: i32| {
                with_memory(&mut caller, |host, memory| {
                    host.store(memory, op, (np, nl), (dp, len))
                })
                .unwrap_or(-1)
            },
        )?;
        let instance = linker
            .instantiate(&mut store, &module)
            .context("Could not instantiate VIBE firmware")?;
        let memory = match instance.get_export(&mut store, "memory") {
            Some(Extern::Memory(memory)) => Linear::Plain(memory),
            Some(Extern::SharedMemory(memory)) => Linear::Shared(memory),
            Some(_) => bail!("Invalid firmware memory export"),
            None => bail!("Missing firmware memory"),
        };
        let exports = Export::ALL.map(|export| {
            let func = instance.get_func(&mut store, export.name())?;
            let ty = func.ty(&store);
            let (params, result) = export.signature();
            let same = |a: &ValType, b: &Ty| match b {
                Ty::I32 => a.is_i32(),
                Ty::F32 => a.is_f32(),
            };
            let matches = ty.params().len() == params.len()
                && ty.params().zip(params).all(|(a, b)| same(&a, b))
                && ty.results().len() == usize::from(result.is_some())
                && ty.results().zip(result).all(|(a, b)| same(&a, &b));
            matches.then_some(func)
        });
        Ok(Self {
            store,
            memory,
            exports,
        })
    }
}

fn with_memory<R>(
    caller: &mut Caller<'_, Data>,
    f: impl FnOnce(&mut Host, &mut dyn GuestMemory) -> R,
) -> Option<R> {
    match caller.get_export("memory")? {
        Extern::Memory(memory) => {
            let (mut bytes, data) = memory.data_and_store_mut(caller);
            Some(f(&mut data.host, &mut bytes))
        }
        Extern::SharedMemory(memory) => {
            Some(f(&mut caller.data_mut().host, &mut Shared(memory.data())))
        }
        _ => None,
    }
}

impl Guest for Wasm {
    fn has(&self, export: Export) -> bool {
        self.exports[export as usize].is_some()
    }

    fn call(&mut self, export: Export, args: &[Val]) -> Result<Option<Val>> {
        let func = self.exports[export as usize]
            .as_ref()
            .with_context(|| format!("Firmware does not export {}", export.name()))?;
        self.store.set_epoch_deadline(if export == Export::Init {
            INIT_TICKS
        } else {
            CALL_TICKS
        });
        let mut params = [wasmtime::Val::I32(0); 5];
        for (to, from) in params.iter_mut().zip(args) {
            *to = match *from {
                Val::I32(n) => wasmtime::Val::I32(n),
                Val::F32(n) => wasmtime::Val::F32(n.to_bits()),
            };
        }
        let mut result = [wasmtime::Val::I32(0)];
        let returns = usize::from(export.signature().1.is_some());
        let params = params.get(..args.len()).context("Too many arguments")?;
        func.call(&mut self.store, params, &mut result[..returns])
            .with_context(|| format!("{} failed", export.name()))?;
        Ok((returns == 1).then(|| match result[0] {
            wasmtime::Val::F32(bits) => Val::F32(f32::from_bits(bits)),
            ref other => Val::I32(other.unwrap_i32()),
        }))
    }

    fn read(&mut self, at: usize, out: &mut [u8]) -> Option<()> {
        match &self.memory {
            Linear::Plain(memory) => memory.read(&self.store, at, out).ok(),
            Linear::Shared(memory) => Shared(memory.data()).read(at, out),
        }
    }

    fn memory_size(&mut self) -> usize {
        match &self.memory {
            Linear::Plain(memory) => memory.data_size(&self.store),
            Linear::Shared(memory) => memory.data_size(),
        }
    }

    fn host(&mut self) -> &mut Host {
        &mut self.store.data_mut().host
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub message: String,
    pub trap: Option<String>,
    pub backtrace: Vec<String>,
}

impl Fault {
    pub fn of(error: &anyhow::Error) -> Self {
        let backtrace = error
            .downcast_ref::<WasmBacktrace>()
            .map(|trace| {
                trace
                    .frames()
                    .iter()
                    .map(|frame| {
                        let name = frame.func_name().unwrap_or("?");
                        match frame.module_offset() {
                            Some(at) => format!("{name} @ {at:#x}"),
                            None => format!("{name} #{}", frame.func_index()),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let message = error
            .chain()
            .map(ToString::to_string)
            .filter(|cause| !cause.contains("wasm backtrace:"))
            .collect::<Vec<_>>()
            .join(": ");
        Self {
            message,
            trap: error.downcast_ref::<Trap>().map(|trap| format!("{trap:?}")),
            backtrace,
        }
    }
}

type Compiled = ([u8; 32], Module);
static ENGINE: OnceLock<Engine> = OnceLock::new();
static MODULES: Mutex<VecDeque<Compiled>> = Mutex::new(VecDeque::new());

fn engine() -> Result<Engine> {
    if let Some(engine) = ENGINE.get() {
        return Ok(engine.clone());
    }
    let mut config = Config::default();
    config.epoch_interruption(true);
    let new = Engine::new(&config)?;
    Ok(ENGINE
        .get_or_init(|| {
            let ticker = new.clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(TICK);
                    ticker.increment_epoch();
                }
            });
            new
        })
        .clone())
}

fn compile(bytes: &[u8]) -> Result<(Engine, Module)> {
    let engine = engine()?;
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
    if cache.len() >= CACHED_MODULES {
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
    crate::paths::compiled().join(format!("{name}-{:016x}.cwasm", engine_hash.finish()))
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
