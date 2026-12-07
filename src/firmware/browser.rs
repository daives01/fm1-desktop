use super::{
    Guest,
    abi::{Export, Ty, Val},
    host::{GuestMemory, Host},
};
use anyhow::{Context, Result, anyhow, bail};
use js_sys::{Array, Function, Object, Reflect, Uint8Array, WebAssembly};
use sha2::{Digest, Sha256};
use std::{
    cell::{RefCell, UnsafeCell},
    collections::VecDeque,
    rc::Rc,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;

const MEMORY_LIMIT: usize = 512 * 1024 * 1024;
const CACHED_MODULES: usize = 4;

thread_local! {
    static MODULES: RefCell<VecDeque<([u8; 32], WebAssembly::Module)>> = RefCell::default();
}

pub async fn prepare(bytes: &[u8]) -> Result<()> {
    if !bytes.starts_with(b"\0asm") {
        return Ok(());
    }
    let key: [u8; 32] = Sha256::digest(bytes).into();
    if MODULES.with(|m| m.borrow().iter().any(|(k, _)| *k == key)) {
        return Ok(());
    }
    let compiled = JsFuture::from(WebAssembly::compile(&Uint8Array::from(bytes)))
        .await
        .map_err(js_error)
        .context("Invalid WebAssembly module")?;
    MODULES.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= CACHED_MODULES {
            m.pop_front();
        }
        m.push_back((key, compiled.unchecked_into()));
    });
    Ok(())
}

fn module(bytes: &[u8]) -> Result<WebAssembly::Module> {
    let key: [u8; 32] = Sha256::digest(bytes).into();
    if let Some(found) = MODULES.with(|m| {
        m.borrow()
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, module)| module.clone())
    }) {
        return Ok(found);
    }
    WebAssembly::Module::new(&Uint8Array::from(bytes))
        .map_err(js_error)
        .context("Invalid WebAssembly module")
}

fn js_error(value: JsValue) -> anyhow::Error {
    let text = value
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.to_string()))
        .or_else(|| value.as_string())
        .unwrap_or_else(|| format!("{value:?}"));
    anyhow!(text)
}

struct Linear(WebAssembly::Memory);

impl Linear {
    fn view(&self, at: usize, len: usize) -> Option<Uint8Array> {
        let buffer = self.0.buffer();
        let size = Reflect::get(&buffer, &"byteLength".into()).ok()?.as_f64()? as usize;
        if at.checked_add(len)? > size {
            return None;
        }
        Some(Uint8Array::new_with_byte_offset_and_length(
            &buffer,
            u32::try_from(at).ok()?,
            u32::try_from(len).ok()?,
        ))
    }

    fn size(&self) -> usize {
        Reflect::get(&self.0.buffer(), &"byteLength".into())
            .ok()
            .and_then(|n| n.as_f64())
            .unwrap_or(0.) as usize
    }
}

impl GuestMemory for Linear {
    fn read(&self, at: usize, out: &mut [u8]) -> Option<()> {
        self.view(at, out.len())?.copy_to(out);
        Some(())
    }

    fn write(&mut self, at: usize, bytes: &[u8]) -> Option<()> {
        self.view(at, bytes.len())?.copy_from(bytes);
        Some(())
    }
}

type Shared = Rc<(UnsafeCell<Host>, RefCell<Option<Linear>>)>;

pub struct Wasm {
    shared: Shared,
    exports: [Option<Function>; Export::ALL.len()],
    _imports: Vec<JsValue>,
}

// SAFETY: wasm32-unknown-unknown is built without atomics, so the page has one thread and a
// guest never leaves it.
unsafe impl Send for Wasm {}

fn with_memory<R>(
    shared: &Shared,
    f: impl FnOnce(&mut Host, &mut dyn GuestMemory) -> R,
) -> Option<R> {
    let mut memory = shared.1.borrow_mut();
    let memory = memory.as_mut()?;
    // SAFETY: the host is only reached from a guest import while `Wasm::call` runs, and `call`
    // holds `&mut Wasm`, so no `&mut Host` from `Guest::host` is alive at the same time.
    let host = unsafe { &mut *shared.0.get() };
    Some(f(host, memory))
}

impl Wasm {
    pub fn instantiate(bytes: &[u8], host: Host) -> Result<Self> {
        let module = module(bytes)?;
        let shared: Shared = Rc::new((UnsafeCell::new(host), RefCell::new(None)));
        let env = Object::new();
        let log = {
            let shared = shared.clone();
            Closure::<dyn Fn(i32, i32)>::new(move |ptr, len| {
                with_memory(&shared, |host, memory| host.log(memory, ptr, len));
            })
        };
        let request = Closure::<dyn Fn(i32)>::new(|_| {});
        let store = {
            let shared = shared.clone();
            Closure::<dyn Fn(i32, i32, i32, i32, i32) -> i32>::new(move |op, np, nl, dp, len| {
                with_memory(&shared, |host, memory| {
                    host.store(memory, op, (np, nl), (dp, len))
                })
                .unwrap_or(-1)
            })
        };
        let set = |name: &str, f: &JsValue| Reflect::set(&env, &name.into(), f).map(drop);
        set("vibe_host_log", log.as_ref()).map_err(js_error)?;
        set("vibe_host_request", request.as_ref()).map_err(js_error)?;
        set("vibe_host_store", store.as_ref()).map_err(js_error)?;
        let imports = Object::new();
        Reflect::set(&imports, &"env".into(), &env).map_err(js_error)?;
        let instance = WebAssembly::Instance::new(&module, &imports)
            .map_err(js_error)
            .context("Could not instantiate VIBE firmware")?;
        let exported = instance.exports();
        let memory = Reflect::get(&exported, &"memory".into())
            .ok()
            .and_then(|m| m.dyn_into::<WebAssembly::Memory>().ok())
            .context("Missing firmware memory")?;
        let linear = Linear(memory);
        if linear.size() > MEMORY_LIMIT {
            bail!("Firmware memory exceeds 512 MiB");
        }
        *shared.1.borrow_mut() = Some(linear);
        let exports = Export::ALL.map(|export| {
            let func = Reflect::get(&exported, &export.name().into())
                .ok()?
                .dyn_into::<Function>()
                .ok()?;
            (func.length() as usize == export.signature().0.len()).then_some(func)
        });
        Ok(Self {
            shared,
            exports,
            _imports: vec![
                log.into_js_value(),
                request.into_js_value(),
                store.into_js_value(),
            ],
        })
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
        let params: Array = args
            .iter()
            .map(|arg| match *arg {
                Val::I32(n) => JsValue::from(n),
                Val::F32(n) => JsValue::from(n),
            })
            .collect();
        let result = func
            .apply(&JsValue::NULL, &params)
            .map_err(js_error)
            .with_context(|| format!("{} failed", export.name()))?;
        Ok(export.signature().1.map(|ty| {
            let n = result.as_f64().unwrap_or(0.);
            match ty {
                Ty::I32 => Val::I32(n as i32),
                Ty::F32 => Val::F32(n as f32),
            }
        }))
    }

    fn read(&mut self, at: usize, out: &mut [u8]) -> Option<()> {
        self.shared.1.borrow().as_ref()?.read(at, out)
    }

    fn memory_size(&mut self) -> usize {
        self.shared.1.borrow().as_ref().map_or(0, Linear::size)
    }

    fn host(&mut self) -> &mut Host {
        // SAFETY: imports reach the host only during `call`, which needs `&mut self` too, so this
        // borrow is unique for as long as it lives.
        unsafe { &mut *self.shared.0.get() }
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
        Self {
            message: error
                .chain()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(": "),
            trap: None,
            backtrace: Vec::new(),
        }
    }
}
