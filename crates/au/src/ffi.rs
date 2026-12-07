use std::ffi::{c_char, c_void};

pub type OSStatus = i32;
pub type Method = Option<unsafe extern "C" fn()>;

pub const NO_ERR: OSStatus = 0;
pub const PARAM_ERR: OSStatus = -50;
pub const INVALID_PROPERTY: OSStatus = -10879;
pub const INVALID_PARAMETER: OSStatus = -10878;
pub const INVALID_ELEMENT: OSStatus = -10877;
pub const TOO_MANY_FRAMES: OSStatus = -10874;
pub const FORMAT_NOT_SUPPORTED: OSStatus = -10868;
pub const UNINITIALIZED: OSStatus = -10867;
pub const INVALID_SCOPE: OSStatus = -10866;
pub const NOT_WRITABLE: OSStatus = -10865;
pub const INVALID_VALUE: OSStatus = -10851;
pub const INITIALIZED: OSStatus = -10849;

pub const GLOBAL: u32 = 0;
pub const INPUT: u32 = 1;
pub const OUTPUT: u32 = 2;

pub const PRE_RENDER: u32 = 1 << 2;
pub const POST_RENDER: u32 = 1 << 3;

pub const fn code(text: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*text)
}

#[repr(C)]
pub struct Description {
    pub kind: u32,
    pub subtype: u32,
    pub manufacturer: u32,
    pub flags: u32,
    pub mask: u32,
}

#[repr(C)]
pub struct Interface {
    pub open: unsafe extern "C" fn(*mut c_void, *mut c_void) -> OSStatus,
    pub close: unsafe extern "C" fn(*mut c_void) -> OSStatus,
    pub lookup: unsafe extern "C" fn(i16) -> Method,
    pub reserved: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StreamFormat {
    pub rate: f64,
    pub id: u32,
    pub flags: u32,
    pub bytes_per_packet: u32,
    pub frames_per_packet: u32,
    pub bytes_per_frame: u32,
    pub channels: u32,
    pub bits: u32,
    pub reserved: u32,
}

pub const LPCM: u32 = code(b"lpcm");
pub const FLOAT: u32 = 1;
pub const PACKED: u32 = 8;
pub const NON_INTERLEAVED: u32 = 0x20;

#[repr(C)]
pub struct Buffer {
    pub channels: u32,
    pub bytes: u32,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct BufferList {
    pub count: u32,
    pub buffers: [Buffer; 1],
}

#[repr(C)]
pub struct ChannelInfo {
    pub input: i16,
    pub output: i16,
}

#[repr(C)]
pub struct Preset {
    pub number: i32,
    pub name: CFString,
}

pub type CFString = *const c_void;
pub type Render = unsafe extern "C" fn(
    *mut c_void,
    *mut u32,
    *const c_void,
    u32,
    u32,
    *mut BufferList,
) -> OSStatus;
pub type Listener = unsafe extern "C" fn(*mut c_void, *mut c_void, u32, u32, u32);

const UTF8: u32 = 0x0800_0100;
const SINT32: isize = 3;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDictionaryCreateMutable(
        alloc: *const c_void,
        capacity: isize,
        keys: *const c_void,
        values: *const c_void,
    ) -> *mut c_void;
    fn CFDictionarySetValue(dict: *mut c_void, key: *const c_void, value: *const c_void);
    fn CFNumberCreate(alloc: *const c_void, kind: isize, value: *const c_void) -> *const c_void;
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        text: *const c_char,
        encoding: u32,
    ) -> CFString;
    fn CFArrayCreate(
        alloc: *const c_void,
        values: *const *const c_void,
        count: isize,
        callbacks: *const c_void,
    ) -> *const c_void;
    fn CFURLCreateWithFileSystemPath(
        alloc: *const c_void,
        path: CFString,
        style: isize,
        directory: bool,
    ) -> *const c_void;
    fn CFRelease(object: *const c_void);
}

pub fn string(text: &std::ffi::CStr) -> CFString {
    // SAFETY: text is a valid C string.
    unsafe { CFStringCreateWithCString(std::ptr::null(), text.as_ptr(), UTF8) }
}

fn number(value: i32) -> *const c_void {
    // SAFETY: value is a readable SInt32.
    unsafe { CFNumberCreate(std::ptr::null(), SINT32, std::ptr::from_ref(&value).cast()) }
}

pub fn class_info(
    kind: u32,
    subtype: u32,
    manufacturer: u32,
    name: &std::ffi::CStr,
) -> *const c_void {
    // SAFETY: standard CoreFoundation construction; every created value is released after the dictionary retains it.
    unsafe {
        let dict = CFDictionaryCreateMutable(
            std::ptr::null(),
            0,
            std::ptr::addr_of!(kCFTypeDictionaryKeyCallBacks),
            std::ptr::addr_of!(kCFTypeDictionaryValueCallBacks),
        );
        let numbers = [
            (c"version", 0),
            (c"type", kind as i32),
            (c"subtype", subtype as i32),
            (c"manufacturer", manufacturer as i32),
        ];
        for (key, value) in numbers {
            let (key, value) = (string(key), number(value));
            CFDictionarySetValue(dict, key, value);
            CFRelease(key);
            CFRelease(value);
        }
        let (key, value) = (string(c"name"), string(name));
        CFDictionarySetValue(dict, key, value);
        CFRelease(key);
        CFRelease(value);
        dict
    }
}

pub fn preset_array(preset: &'static Preset) -> *const c_void {
    let values = [std::ptr::from_ref(preset).cast::<c_void>()];
    // SAFETY: one raw pointer to a 'static preset, no retain callbacks.
    unsafe { CFArrayCreate(std::ptr::null(), values.as_ptr(), 1, std::ptr::null()) }
}

#[repr(C)]
pub struct CocoaViewInfo {
    pub bundle: *const c_void,
    pub class: CFString,
}

pub fn directory_url(path: &std::ffi::CStr) -> *const c_void {
    let path = string(path);
    // SAFETY: path is a live CFString and style 0 is kCFURLPOSIXPathStyle.
    let url = unsafe { CFURLCreateWithFileSystemPath(std::ptr::null(), path, 0, true) };
    // SAFETY: path was created above and the URL holds its own copy.
    unsafe { CFRelease(path) };
    url
}
