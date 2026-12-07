#![expect(clippy::print_stdout, reason = "command-line output")]

use objc2::{MainThreadMarker, MainThreadOnly, msg_send, rc::Retained, runtime::AnyClass};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBitmapImageFileType, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSDate, NSDictionary, NSPoint, NSRect, NSRunLoop, NSSize, NSString, NSUInteger, NSURL,
};
use std::{env, ffi::c_void, fs, ptr};

#[repr(C)]
struct Description {
    kind: u32,
    subtype: u32,
    manufacturer: u32,
    flags: u32,
    mask: u32,
}

#[repr(C)]
struct CocoaViewInfo {
    bundle: *const NSURL,
    class: *const NSString,
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioComponentFindNext(from: *mut c_void, desc: *const Description) -> *mut c_void;
    fn AudioComponentInstanceNew(component: *mut c_void, unit: *mut *mut c_void) -> i32;
    fn AudioComponentInstanceDispose(unit: *mut c_void) -> i32;
    fn AudioUnitInitialize(unit: *mut c_void) -> i32;
    fn AudioUnitUninitialize(unit: *mut c_void) -> i32;
    fn AudioUnitGetProperty(
        unit: *mut c_void,
        id: u32,
        scope: u32,
        element: u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let out = args.get(1).expect("usage: view OUT.png [SECONDS]");
    let seconds: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.5);
    let mtm = MainThreadMarker::new().expect("main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let desc = Description {
        kind: u32::from_be_bytes(*b"aumu"),
        subtype: u32::from_be_bytes(*b"Fm1d"),
        manufacturer: u32::from_be_bytes(*b"FmDk"),
        flags: 0,
        mask: 0,
    };
    let mut unit = ptr::null_mut();
    // SAFETY: plain AudioToolbox calls with valid arguments.
    let info = unsafe {
        let component = AudioComponentFindNext(ptr::null_mut(), &desc);
        assert!(!component.is_null(), "component not found");
        assert_eq!(AudioComponentInstanceNew(component, &mut unit), 0);
        assert_eq!(AudioUnitInitialize(unit), 0);
        let mut info = CocoaViewInfo {
            bundle: ptr::null(),
            class: ptr::null(),
        };
        let mut size = size_of::<CocoaViewInfo>() as u32;
        assert_eq!(
            AudioUnitGetProperty(unit, 31, 0, 0, ptr::from_mut(&mut info).cast(), &mut size),
            0
        );
        info
    };
    // SAFETY: the property returns retained CoreFoundation objects, toll-free bridged.
    let (bundle, name) = unsafe { (&*info.bundle, &*info.class) };
    println!("bundle {:?}, class {name}", bundle.path());
    let class = AnyClass::get(&std::ffi::CString::new(name.to_string()).unwrap()).expect("class");
    // SAFETY: the factory class takes no initialiser arguments.
    let factory: Retained<objc2::runtime::NSObject> = unsafe { msg_send![class, new] };
    // SAFETY: the protocol methods have these signatures.
    let version: NSUInteger = unsafe { msg_send![&*factory, interfaceVersion] };
    assert_eq!(version, 0);
    let size = NSSize::new(520., 300.);
    // SAFETY: as above; the unit is a live AudioUnit.
    let view: Retained<NSView> =
        unsafe { msg_send![&*factory, uiViewForAudioUnit: unit, withSize: size] };
    let frame = NSRect::new(NSPoint::ZERO, size);
    // SAFETY: a plain borderless window that is never ordered front.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    window.setContentView(Some(&view));
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
    let rep = view
        .bitmapImageRepForCachingDisplayInRect(view.bounds())
        .expect("bitmap");
    view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &rep);
    // SAFETY: an empty property dictionary is valid.
    let png = unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .expect("png");
    fs::write(out, png.to_vec()).expect("write png");
    window.setContentView(None);
    drop(view);
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.2));
    // SAFETY: valid unit.
    unsafe {
        AudioUnitUninitialize(unit);
        AudioComponentInstanceDispose(unit);
    }
    println!("wrote {out}");
}
