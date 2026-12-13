mod ffi;
mod supervisor;
mod view;

use ffi::*;
use fm1_bridge::{AHEAD, Bridge, Pulse, Token};
use std::{
    ffi::c_void,
    mem::{size_of, transmute},
    ptr, slice,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock,
        atomic::{
            AtomicBool, AtomicU32, AtomicUsize,
            Ordering::{Acquire, Relaxed, Release},
        },
    },
    time::Instant,
};
use supervisor::Supervisor;

const KIND: u32 = code(b"aumu");
const SUBTYPE: u32 = code(b"Fm1d");
const MANUFACTURER: u32 = code(b"FmDk");
const NAME: &std::ffi::CStr = c"FM-1 Desktop: FM-1 Desktop";
const DEFAULT_FRAMES: u32 = 1156;
const MAX_FRAMES: u32 = 16384;
const HOST_CALLBACKS_SIZE: u32 = 6 * 8;

mod select {
    pub const INITIALIZE: i16 = 0x0001;
    pub const UNINITIALIZE: i16 = 0x0002;
    pub const GET_PROPERTY_INFO: i16 = 0x0003;
    pub const GET_PROPERTY: i16 = 0x0004;
    pub const SET_PROPERTY: i16 = 0x0005;
    pub const GET_PARAMETER: i16 = 0x0006;
    pub const SET_PARAMETER: i16 = 0x0007;
    pub const RESET: i16 = 0x0009;
    pub const ADD_LISTENER: i16 = 0x000A;
    pub const REMOVE_LISTENER: i16 = 0x000B;
    pub const RENDER: i16 = 0x000E;
    pub const ADD_NOTIFY: i16 = 0x000F;
    pub const REMOVE_NOTIFY: i16 = 0x0010;
    pub const REMOVE_LISTENER_DATA: i16 = 0x0012;
    pub const MIDI_EVENT: i16 = 0x0101;
    pub const SYSEX: i16 = 0x0102;
    pub const START_NOTE: i16 = 0x0105;
    pub const STOP_NOTE: i16 = 0x0106;
}

mod property {
    pub const CLASS_INFO: u32 = 0;
    pub const MAKE_CONNECTION: u32 = 1;
    pub const SAMPLE_RATE: u32 = 2;
    pub const PARAMETER_LIST: u32 = 3;
    pub const STREAM_FORMAT: u32 = 8;
    pub const ELEMENT_COUNT: u32 = 11;
    pub const LATENCY: u32 = 12;
    pub const SUPPORTED_NUM_CHANNELS: u32 = 13;
    pub const MAXIMUM_FRAMES: u32 = 14;
    pub const TAIL_TIME: u32 = 20;
    pub const COCOA_UI: u32 = 31;
    pub const LAST_RENDER_ERROR: u32 = 22;
    pub const SET_RENDER_CALLBACK: u32 = 23;
    pub const FACTORY_PRESETS: u32 = 24;
    pub const HOST_CALLBACKS: u32 = 27;
    pub const IN_PLACE: u32 = 29;
    pub const PRESENT_PRESET: u32 = 36;
    pub const SHOULD_ALLOCATE: u32 = 51;
}
use property as prop;

struct Preset(ffi::Preset);

// SAFETY: the preset is immutable and its string is never released.
unsafe impl Sync for Preset {}
// SAFETY: as above.
unsafe impl Send for Preset {}

static DEFAULT_PRESET: OnceLock<Preset> = OnceLock::new();

fn default_preset() -> &'static ffi::Preset {
    &DEFAULT_PRESET
        .get_or_init(|| {
            Preset(ffi::Preset {
                number: 0,
                name: string(c"Default"),
            })
        })
        .0
}

struct Config {
    format: StreamFormat,
    max_frames: u32,
    allocate: [u32; 2],
    host: [u8; HOST_CALLBACKS_SIZE as usize],
}

struct Realtime {
    stage: Vec<[f32; 2]>,
    scratch: Vec<f32>,
    app: Option<Pulse>,
    flowing: bool,
}

type Notify = (Render, usize);
type Listening = (u32, Listener, usize);

#[repr(C)]
struct Plugin {
    interface: Interface,
    instance: AtomicUsize,
    config: Mutex<Config>,
    initialized: AtomicBool,
    max_frames: AtomicU32,
    token: Token,
    bridge: Arc<OnceLock<Bridge>>,
    supervisor: Mutex<Option<Supervisor>>,
    realtime: Mutex<Realtime>,
    notifies: Mutex<Vec<Notify>>,
    listeners: Mutex<Vec<Listening>>,
}

fn format(rate: f64, interleaved: bool) -> StreamFormat {
    let (flags, bytes) = if interleaved {
        (FLOAT | PACKED, 8)
    } else {
        (FLOAT | PACKED | NON_INTERLEAVED, 4)
    };
    StreamFormat {
        rate,
        id: LPCM,
        flags,
        bytes_per_packet: bytes,
        frames_per_packet: 1,
        bytes_per_frame: bytes,
        channels: 2,
        bits: 32,
        reserved: 0,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[unsafe(no_mangle)]
pub extern "C" fn Fm1DesktopFactory(_: *const Description) -> *mut Interface {
    let plugin = Box::new(Plugin {
        interface: Interface {
            open,
            close,
            lookup,
            reserved: ptr::null_mut(),
        },
        instance: AtomicUsize::new(0),
        config: Mutex::new(Config {
            format: format(44100., false),
            max_frames: DEFAULT_FRAMES,
            allocate: [1, 1],
            host: [0; HOST_CALLBACKS_SIZE as usize],
        }),
        initialized: AtomicBool::new(false),
        max_frames: AtomicU32::new(DEFAULT_FRAMES),
        token: Token::new(),
        bridge: Arc::new(OnceLock::new()),
        supervisor: Mutex::new(None),
        realtime: Mutex::new(Realtime {
            stage: Vec::new(),
            scratch: Vec::new(),
            app: None,
            flowing: false,
        }),
        notifies: Mutex::new(Vec::new()),
        listeners: Mutex::new(Vec::new()),
    });
    Box::into_raw(plugin).cast()
}

fn me<'a>(this: *mut c_void) -> &'a Plugin {
    // SAFETY: hosts pass back the pointer the factory returned, which stays valid until Close.
    unsafe { &*this.cast::<Plugin>() }
}

unsafe extern "C" fn open(this: *mut c_void, instance: *mut c_void) -> OSStatus {
    let plugin = me(this);
    plugin.instance.store(instance as usize, Relaxed);
    view::register(instance, plugin.token);
    NO_ERR
}

unsafe extern "C" fn close(this: *mut c_void) -> OSStatus {
    view::forget(me(this).instance.load(Relaxed) as *mut c_void);
    // SAFETY: the pointer came from Box::into_raw in the factory and the host closes each instance once.
    drop(unsafe { Box::from_raw(this.cast::<Plugin>()) });
    NO_ERR
}

macro_rules! method {
    ($f:expr) => {
        // SAFETY: the host calls each selector with the C signature of $f.
        Some(unsafe { transmute::<*const (), unsafe extern "C" fn()>($f as *const ()) })
    };
}

unsafe extern "C" fn lookup(selector: i16) -> Method {
    match selector {
        select::INITIALIZE => method!(initialize as unsafe extern "C" fn(_) -> _),
        select::UNINITIALIZE => method!(uninitialize as unsafe extern "C" fn(_) -> _),
        select::GET_PROPERTY_INFO => {
            method!(get_property_info as unsafe extern "C" fn(_, _, _, _, _, _) -> _)
        }
        select::GET_PROPERTY => {
            method!(get_property as unsafe extern "C" fn(_, _, _, _, _, _) -> _)
        }
        select::SET_PROPERTY => {
            method!(set_property as unsafe extern "C" fn(_, _, _, _, _, _) -> _)
        }
        select::GET_PARAMETER => method!(get_parameter as unsafe extern "C" fn(_, _, _, _, _) -> _),
        select::SET_PARAMETER => {
            method!(set_parameter as unsafe extern "C" fn(_, _, _, _, _, _) -> _)
        }
        select::RESET => method!(reset as unsafe extern "C" fn(_, _, _) -> _),
        select::ADD_LISTENER => method!(add_listener as unsafe extern "C" fn(_, _, _, _) -> _),
        select::REMOVE_LISTENER => method!(remove_listener as unsafe extern "C" fn(_, _, _) -> _),
        select::REMOVE_LISTENER_DATA => {
            method!(remove_listener_data as unsafe extern "C" fn(_, _, _, _) -> _)
        }
        select::ADD_NOTIFY => method!(add_notify as unsafe extern "C" fn(_, _, _) -> _),
        select::REMOVE_NOTIFY => method!(remove_notify as unsafe extern "C" fn(_, _, _) -> _),
        select::RENDER => method!(render as unsafe extern "C" fn(_, _, _, _, _, _) -> _),
        select::MIDI_EVENT => method!(midi_event as unsafe extern "C" fn(_, _, _, _, _) -> _),
        select::SYSEX => method!(sysex as unsafe extern "C" fn(_, _, _) -> _),
        select::START_NOTE => method!(start_note as unsafe extern "C" fn(_, _, _, _, _, _) -> _),
        select::STOP_NOTE => method!(stop_note as unsafe extern "C" fn(_, _, _, _) -> _),
        _ => None,
    }
}

impl Plugin {
    fn changed(&self, property: u32, scope: u32, element: u32) {
        let listeners: Vec<_> = lock(&self.listeners)
            .iter()
            .filter(|l| l.0 == property)
            .copied()
            .collect();
        let instance = self.instance.load(Relaxed) as *mut c_void;
        for (_, proc, data) in listeners {
            // SAFETY: the host registered this callback for this property.
            unsafe { proc(data as *mut c_void, instance, property, scope, element) };
        }
    }

    fn check(scope: u32, element: u32, wanted: u32) -> Result<(), OSStatus> {
        if scope != wanted {
            Err(INVALID_SCOPE)
        } else if element != 0 {
            Err(INVALID_ELEMENT)
        } else {
            Ok(())
        }
    }

    fn info(&self, id: u32, scope: u32, element: u32) -> Result<(u32, bool), OSStatus> {
        match id {
            prop::CLASS_INFO => Self::check(scope, element, GLOBAL).map(|()| (8, true)),
            prop::SAMPLE_RATE => Self::check(scope, element, OUTPUT).map(|()| (8, true)),
            prop::STREAM_FORMAT => Self::check(scope, element, OUTPUT)
                .map(|()| (size_of::<StreamFormat>() as u32, true)),
            prop::PARAMETER_LIST => Ok((0, false)),
            prop::ELEMENT_COUNT if scope <= OUTPUT => Ok((4, false)),
            prop::ELEMENT_COUNT => Err(INVALID_SCOPE),
            prop::LATENCY | prop::TAIL_TIME => {
                Self::check(scope, element, GLOBAL).map(|()| (8, false))
            }
            prop::SUPPORTED_NUM_CHANNELS => Self::check(scope, element, GLOBAL)
                .map(|()| (size_of::<ChannelInfo>() as u32, false)),
            prop::MAXIMUM_FRAMES => Self::check(scope, element, GLOBAL).map(|()| (4, true)),
            prop::COCOA_UI => Self::check(scope, element, GLOBAL)
                .map(|()| (size_of::<CocoaViewInfo>() as u32, false)),
            prop::LAST_RENDER_ERROR | prop::IN_PLACE => {
                Self::check(scope, element, GLOBAL).map(|()| (4, false))
            }
            prop::FACTORY_PRESETS => Self::check(scope, element, GLOBAL).map(|()| (8, false)),
            prop::PRESENT_PRESET => Self::check(scope, element, GLOBAL)
                .map(|()| (size_of::<ffi::Preset>() as u32, true)),
            prop::HOST_CALLBACKS => {
                Self::check(scope, element, GLOBAL).map(|()| (HOST_CALLBACKS_SIZE, true))
            }
            prop::SHOULD_ALLOCATE if scope == INPUT || scope == OUTPUT => Ok((4, true)),
            prop::SHOULD_ALLOCATE => Err(INVALID_SCOPE),
            prop::MAKE_CONNECTION | prop::SET_RENDER_CALLBACK => Err(if scope == INPUT {
                INVALID_ELEMENT
            } else {
                INVALID_SCOPE
            }),
            _ => Err(INVALID_PROPERTY),
        }
    }

    fn read(&self, id: u32, scope: u32, out: *mut c_void) -> OSStatus {
        let config = lock(&self.config);
        match id {
            prop::CLASS_INFO => put(out, class_info(KIND, SUBTYPE, MANUFACTURER, NAME)),
            prop::SAMPLE_RATE => put(out, config.format.rate),
            prop::STREAM_FORMAT => put(out, config.format),
            prop::ELEMENT_COUNT => put(out, u32::from(scope != INPUT)),
            prop::LATENCY => {
                let ahead = self
                    .bridge
                    .get()
                    .filter(|b| b.owner() == Some(self.token))
                    .map_or(AHEAD, Bridge::ahead);
                put(out, ahead as f64 / config.format.rate)
            }
            prop::TAIL_TIME => put(out, 0_f64),
            prop::COCOA_UI => match view::cocoa_info() {
                Some(info) => put(out, info),
                None => INVALID_PROPERTY,
            },
            prop::SUPPORTED_NUM_CHANNELS => put(
                out,
                ChannelInfo {
                    input: 0,
                    output: 2,
                },
            ),
            prop::MAXIMUM_FRAMES => put(out, config.max_frames),
            prop::LAST_RENDER_ERROR | prop::IN_PLACE => put(out, 0_u32),
            prop::FACTORY_PRESETS => put(out, preset_array(default_preset())),
            prop::PRESENT_PRESET => put(
                out,
                ffi::Preset {
                    number: 0,
                    name: default_preset().name,
                },
            ),
            prop::HOST_CALLBACKS => {
                // SAFETY: out holds at least HOST_CALLBACKS_SIZE bytes, checked by the caller.
                unsafe {
                    ptr::copy_nonoverlapping(config.host.as_ptr(), out.cast(), config.host.len());
                };
                NO_ERR
            }
            prop::SHOULD_ALLOCATE => put(out, config.allocate[(scope == OUTPUT) as usize]),
            _ => INVALID_PROPERTY,
        }
    }

    fn write(&self, id: u32, scope: u32, data: *const c_void, size: u32) -> OSStatus {
        let initialized = self.initialized.load(Acquire);
        let mut config = lock(&self.config);
        match id {
            prop::CLASS_INFO | prop::PRESENT_PRESET => NO_ERR,
            prop::SAMPLE_RATE | prop::STREAM_FORMAT => {
                if initialized {
                    return INITIALIZED;
                }
                let mut next = config.format;
                if id == prop::SAMPLE_RATE {
                    next.rate = get::<f64>(data, size).unwrap_or(0.);
                } else {
                    let Some(wanted) = get::<StreamFormat>(data, size) else {
                        return INVALID_VALUE;
                    };
                    let interleaved = wanted.flags & NON_INTERLEAVED == 0;
                    let ok = wanted.id == LPCM
                        && wanted.flags & FLOAT != 0
                        && wanted.bits == 32
                        && wanted.channels == 2
                        && wanted.frames_per_packet == 1
                        && wanted.bytes_per_frame == if interleaved { 8 } else { 4 };
                    if !ok {
                        return FORMAT_NOT_SUPPORTED;
                    }
                    next = format(wanted.rate, interleaved);
                }
                if !(8000. ..=384_000.).contains(&next.rate) {
                    return INVALID_VALUE;
                }
                config.format = next;
                drop(config);
                self.changed(prop::STREAM_FORMAT, OUTPUT, 0);
                NO_ERR
            }
            prop::MAXIMUM_FRAMES => match get::<u32>(data, size) {
                Some(frames) if (1..=MAX_FRAMES).contains(&frames) => {
                    config.max_frames = frames;
                    self.max_frames.store(frames, Relaxed);
                    drop(config);
                    self.changed(id, scope, 0);
                    NO_ERR
                }
                _ => INVALID_VALUE,
            },
            prop::HOST_CALLBACKS => {
                if size > HOST_CALLBACKS_SIZE {
                    return INVALID_VALUE;
                }
                // SAFETY: data holds size bytes and config.host is at least that long.
                unsafe {
                    ptr::copy_nonoverlapping(data.cast(), config.host.as_mut_ptr(), size as usize);
                };
                NO_ERR
            }
            prop::SHOULD_ALLOCATE => match get::<u32>(data, size) {
                Some(value) => {
                    config.allocate[(scope == OUTPUT) as usize] = value;
                    NO_ERR
                }
                None => INVALID_VALUE,
            },
            _ => NOT_WRITABLE,
        }
    }
}

fn put<T>(out: *mut c_void, value: T) -> OSStatus {
    // SAFETY: callers size out from info(), which reports size_of::<T>() for the property.
    unsafe { out.cast::<T>().write_unaligned(value) };
    NO_ERR
}

fn get<T: Copy>(data: *const c_void, size: u32) -> Option<T> {
    // SAFETY: size is checked against T before reading.
    (size as usize == size_of::<T>() && !data.is_null())
        .then(|| unsafe { data.cast::<T>().read_unaligned() })
}

unsafe extern "C" fn initialize(this: *mut c_void) -> OSStatus {
    let plugin = me(this);
    if plugin.initialized.load(Acquire) {
        return NO_ERR;
    }
    let (rate, frames) = {
        let config = lock(&plugin.config);
        (config.format.rate as u32, config.max_frames)
    };
    {
        let mut rt = lock(&plugin.realtime);
        rt.stage = vec![[0.; 2]; MAX_FRAMES as usize];
        rt.scratch = vec![0.; MAX_FRAMES as usize * 4];
        rt.app = None;
        rt.flowing = false;
    }
    *lock(&plugin.supervisor) = Some(Supervisor::start(
        plugin.bridge.clone(),
        plugin.token,
        rate,
        frames,
    ));
    plugin.initialized.store(true, Release);
    NO_ERR
}

unsafe extern "C" fn uninitialize(this: *mut c_void) -> OSStatus {
    let plugin = me(this);
    plugin.initialized.store(false, Release);
    lock(&plugin.supervisor).take();
    NO_ERR
}

unsafe extern "C" fn get_property_info(
    this: *mut c_void,
    id: u32,
    scope: u32,
    element: u32,
    size: *mut u32,
    writable: *mut u8,
) -> OSStatus {
    match me(this).info(id, scope, element) {
        Ok((bytes, can_write)) => {
            // SAFETY: the host passes writable out pointers or null.
            unsafe {
                if !size.is_null() {
                    *size = bytes;
                }
                if !writable.is_null() {
                    *writable = u8::from(can_write);
                }
            }
            NO_ERR
        }
        Err(status) => status,
    }
}

unsafe extern "C" fn get_property(
    this: *mut c_void,
    id: u32,
    scope: u32,
    element: u32,
    out: *mut c_void,
    size: *mut u32,
) -> OSStatus {
    let plugin = me(this);
    let (bytes, _) = match plugin.info(id, scope, element) {
        Ok(info) => info,
        Err(status) => return status,
    };
    if size.is_null() {
        return PARAM_ERR;
    }
    // SAFETY: size is non-null and supplied by the host.
    let capacity = unsafe { *size };
    if out.is_null() {
        // SAFETY: as above.
        unsafe { *size = bytes };
        return NO_ERR;
    }
    if capacity < bytes {
        return PARAM_ERR;
    }
    // SAFETY: as above.
    unsafe { *size = bytes };
    if bytes == 0 {
        return NO_ERR;
    }
    plugin.read(id, scope, out)
}

unsafe extern "C" fn set_property(
    this: *mut c_void,
    id: u32,
    scope: u32,
    element: u32,
    data: *const c_void,
    size: u32,
) -> OSStatus {
    let plugin = me(this);
    let (_, writable) = match plugin.info(id, scope, element) {
        Ok(info) => info,
        Err(status) => return status,
    };
    if !writable {
        return NOT_WRITABLE;
    }
    plugin.write(id, scope, data, size)
}

unsafe extern "C" fn get_parameter(
    _: *mut c_void,
    _: u32,
    _: u32,
    _: u32,
    _: *mut f32,
) -> OSStatus {
    INVALID_PARAMETER
}

unsafe extern "C" fn set_parameter(
    _: *mut c_void,
    _: u32,
    _: u32,
    _: u32,
    _: f32,
    _: u32,
) -> OSStatus {
    INVALID_PARAMETER
}

unsafe extern "C" fn reset(_: *mut c_void, _: u32, _: u32) -> OSStatus {
    NO_ERR
}

unsafe extern "C" fn add_listener(
    this: *mut c_void,
    id: u32,
    proc: Listener,
    data: *mut c_void,
) -> OSStatus {
    lock(&me(this).listeners).push((id, proc, data as usize));
    NO_ERR
}

unsafe extern "C" fn remove_listener(this: *mut c_void, id: u32, proc: Listener) -> OSStatus {
    lock(&me(this).listeners).retain(|l| !(l.0 == id && l.1 as usize == proc as usize));
    NO_ERR
}

unsafe extern "C" fn remove_listener_data(
    this: *mut c_void,
    id: u32,
    proc: Listener,
    data: *mut c_void,
) -> OSStatus {
    lock(&me(this).listeners)
        .retain(|l| !(l.0 == id && l.1 as usize == proc as usize && l.2 == data as usize));
    NO_ERR
}

unsafe extern "C" fn add_notify(this: *mut c_void, proc: Render, data: *mut c_void) -> OSStatus {
    lock(&me(this).notifies).push((proc, data as usize));
    NO_ERR
}

unsafe extern "C" fn remove_notify(this: *mut c_void, proc: Render, data: *mut c_void) -> OSStatus {
    lock(&me(this).notifies).retain(|n| !(n.0 as usize == proc as usize && n.1 == data as usize));
    NO_ERR
}

struct Call {
    flags: *mut u32,
    stamp: *const c_void,
    bus: u32,
    frames: u32,
    data: *mut BufferList,
}

impl Plugin {
    fn notify(&self, call: &Call, phase: u32) {
        let Ok(notifies) = self.notifies.try_lock() else {
            return;
        };
        for (proc, data) in notifies.iter() {
            // SAFETY: flags is the host's flags pointer, valid for the call.
            let saved = unsafe { *call.flags };
            // SAFETY: as above.
            unsafe { *call.flags = saved | phase };
            // SAFETY: the host registered this callback with this refcon.
            unsafe {
                proc(
                    *data as *mut c_void,
                    call.flags,
                    call.stamp,
                    call.bus,
                    call.frames,
                    call.data,
                )
            };
            // SAFETY: as above.
            unsafe { *call.flags = saved };
        }
    }

    fn mix(&self, rt: &mut Realtime, frames: usize) -> bool {
        let now = Instant::now();
        let Some(bridge) = self.bridge.get() else {
            return false;
        };
        let app = rt
            .app
            .get_or_insert_with(|| Pulse::stale(bridge.app_beat(), now));
        let live = app.alive(bridge.app_beat(), now) && bridge.owner() == Some(self.token);
        if !live {
            rt.flowing = false;
            return false;
        }
        bridge.beat_plugin(frames as u32);
        let stage = &mut rt.stage[..frames];
        let got = bridge.pop_audio(stage);
        stage[got..].fill([0.; 2]);
        if got < frames && rt.flowing {
            bridge.underrun();
        }
        rt.flowing = got > 0;
        true
    }

    fn deliver(&self, rt: &mut Realtime, frames: usize, data: *mut BufferList) -> OSStatus {
        // SAFETY: the host passes a valid list of `count` buffers.
        let list = unsafe {
            let count = (*data).count as usize;
            slice::from_raw_parts_mut((*data).buffers.as_mut_ptr(), count)
        };
        let Realtime { stage, scratch, .. } = rt;
        let mut spare = scratch.as_mut_ptr();
        let single = list.len() == 1;
        for (index, buffer) in list.iter_mut().enumerate() {
            let channels = buffer.channels.max(1) as usize;
            let bytes = frames * channels * size_of::<f32>();
            if buffer.data.is_null() {
                if channels * frames > scratch.len() / 2 {
                    return TOO_MANY_FRAMES;
                }
                buffer.data = spare.cast();
                // SAFETY: scratch holds two buffers of up to MAX_FRAMES * 2 samples.
                spare = unsafe { spare.add(scratch.len() / 2) };
            } else if (buffer.bytes as usize) < bytes {
                return TOO_MANY_FRAMES;
            }
            buffer.bytes = bytes as u32;
            // SAFETY: the buffer holds frames * channels floats, checked above.
            let out =
                unsafe { slice::from_raw_parts_mut(buffer.data.cast::<f32>(), frames * channels) };
            for (f, frame) in out.chunks_exact_mut(channels).enumerate() {
                for (c, sample) in frame.iter_mut().enumerate() {
                    let side = if single { c } else { index * channels + c };
                    *sample = stage
                        .get(f)
                        .and_then(|s| s.get(side))
                        .copied()
                        .unwrap_or(0.);
                }
            }
        }
        NO_ERR
    }
}

unsafe extern "C" fn render(
    this: *mut c_void,
    flags: *mut u32,
    stamp: *const c_void,
    bus: u32,
    frames: u32,
    data: *mut BufferList,
) -> OSStatus {
    let plugin = me(this);
    if !plugin.initialized.load(Acquire) {
        return UNINITIALIZED;
    }
    if bus != 0 {
        return INVALID_ELEMENT;
    }
    if data.is_null() || flags.is_null() {
        return INVALID_PARAMETER;
    }
    if frames > plugin.max_frames.load(Relaxed) {
        return TOO_MANY_FRAMES;
    }
    let call = Call {
        flags,
        stamp,
        bus,
        frames,
        data,
    };
    plugin.notify(&call, PRE_RENDER);
    let status = match plugin.realtime.try_lock() {
        Ok(mut rt) => {
            if !plugin.mix(&mut rt, frames as usize) {
                rt.stage[..frames as usize].fill([0.; 2]);
            }
            plugin.deliver(&mut rt, frames as usize, data)
        }
        Err(_) => INVALID_PARAMETER,
    };
    plugin.notify(&call, POST_RENDER);
    status
}

unsafe extern "C" fn midi_event(
    this: *mut c_void,
    status: u32,
    data1: u32,
    data2: u32,
    _: u32,
) -> OSStatus {
    let plugin = me(this);
    let Some(bridge) = plugin
        .bridge
        .get()
        .filter(|b| b.owner() == Some(plugin.token))
    else {
        return NO_ERR;
    };
    let length = match status & 0xf0 {
        0xc0 | 0xd0 => 2,
        0xf0 => return NO_ERR,
        _ => 3,
    };
    let bytes = [status as u8, data1 as u8 & 0x7f, data2 as u8 & 0x7f];
    bridge.push_midi(&bytes[..length]);
    NO_ERR
}

unsafe extern "C" fn sysex(_: *mut c_void, _: *const u8, _: u32) -> OSStatus {
    NO_ERR
}

unsafe extern "C" fn start_note(
    _: *mut c_void,
    _: u32,
    _: u32,
    _: *mut u32,
    _: u32,
    _: *const c_void,
) -> OSStatus {
    INVALID_PROPERTY
}

unsafe extern "C" fn stop_note(_: *mut c_void, _: u32, _: u32, _: u32) -> OSStatus {
    INVALID_PROPERTY
}
