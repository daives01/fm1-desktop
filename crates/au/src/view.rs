use crate::{
    ffi::{CocoaViewInfo, directory_url, string},
    supervisor,
};
use block2::RcBlock;
use fm1_bridge::{Bridge, Pulse, SCREEN_HEIGHT, SCREEN_PIXELS, SCREEN_WIDTH, Token};
use objc2::{
    AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class,
    msg_send,
    rc::{Retained, Weak},
    runtime::{AnyObject, NSObject, NSObjectProtocol},
    sel,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSBezelStyle,
    NSBitmapImageRep, NSButton, NSColor, NSDeviceRGBColorSpace, NSFont, NSGraphicsContext,
    NSImageInterpolation, NSLineBreakMode, NSMenuItem, NSPopUpButton, NSRectFill, NSTextField,
    NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSTimer, NSUInteger};
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_void},
    ptr::NonNull,
    sync::Mutex,
    time::Instant,
};

const WIDTH: f64 = 520.;
const HEIGHT: f64 = 300.;
const MARGIN: f64 = 16.;
const SCREEN: (f64, f64) = (288., 192.);
const COLUMN: f64 = MARGIN * 2. + SCREEN.0;
const INTERVAL: f64 = 1. / 30.;
const FACTORY: &str = "FM1DesktopAUFactory";

static UNITS: Mutex<Vec<(usize, Token)>> = Mutex::new(Vec::new());

pub fn register(unit: *mut c_void, token: Token) {
    UNITS.lock().unwrap().push((unit as usize, token));
}

pub fn forget(unit: *mut c_void) {
    UNITS.lock().unwrap().retain(|u| u.0 != unit as usize);
}

fn token_of(unit: usize) -> Option<Token> {
    UNITS
        .lock()
        .unwrap()
        .iter()
        .find(|u| u.0 == unit)
        .map(|u| u.1)
}

pub fn cocoa_info() -> Option<CocoaViewInfo> {
    let _ = (Factory::class(), PluginView::class());
    let mut info = std::mem::MaybeUninit::<libc::Dl_info>::uninit();
    // SAFETY: dladdr only reads the address and fills info.
    let found =
        unsafe { libc::dladdr(crate::Fm1DesktopFactory as *const c_void, info.as_mut_ptr()) };
    if found == 0 {
        return None;
    }
    // SAFETY: dladdr succeeded, so dli_fname points at a C string.
    let image = unsafe { CStr::from_ptr(info.assume_init().dli_fname) };
    let image = std::path::Path::new(image.to_str().ok()?);
    let bundle = image.ancestors().nth(3)?;
    Some(CocoaViewInfo {
        bundle: directory_url(&CString::new(bundle.to_str()?).ok()?),
        class: string(&CString::new(FACTORY).ok()?),
    })
}

#[derive(PartialEq, Clone, Copy)]
enum Link {
    Connecting,
    Playing,
    Offline,
    Taken,
}

struct Parts {
    name: Retained<NSTextField>,
    popup: Retained<NSPopUpButton>,
    status: Retained<NSTextField>,
    open: Retained<NSButton>,
}

struct Live {
    bridge: Option<Bridge>,
    app: Option<Pulse>,
    library: Option<(u32, Option<usize>)>,
    names: Vec<String>,
    seq: Option<u32>,
    link: Link,
    pixels: Vec<u16>,
    rep: Option<Retained<NSBitmapImageRep>>,
    timer: Option<Retained<NSTimer>>,
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.invalidate();
        }
    }
}

struct Ivars {
    token: Option<Token>,
    parts: Parts,
    live: RefCell<Live>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "FM1DesktopAUView"]
    #[ivars = Ivars]
    struct PluginView;

    unsafe impl NSObjectProtocol for PluginView {}

    impl PluginView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            color(0x1d1d1f).set();
            NSRectFill(self.bounds());
            let live = self.ivars().live.borrow();
            let frame = screen_frame();
            color(0x2b2b2e).set();
            NSRectFill(NSRect::new(
                NSPoint::new(frame.origin.x - 1., frame.origin.y - 1.),
                NSSize::new(frame.size.width + 2., frame.size.height + 2.),
            ));
            color(0x000000).set();
            NSRectFill(frame);
            if let (Some(rep), Some(context)) = (&live.rep, NSGraphicsContext::currentContext())
                && live.seq.is_some()
                && live.link != Link::Offline
            {
                context.setImageInterpolation(NSImageInterpolation::None);
                rep.drawInRect(frame);
            }
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn did_move_to_window(&self) {
            let mut live = self.ivars().live.borrow_mut();
            if let Some(timer) = live.timer.take() {
                timer.invalidate();
            }
            if self.window().is_none() {
                return;
            }
            let weak = Weak::from_retained(&self.retain());
            let tick = RcBlock::new(move |timer: NonNull<NSTimer>| {
                match weak.load().filter(|view| view.window().is_some()) {
                    Some(view) => view.refresh(),
                    // SAFETY: the timer pointer is valid for the callback.
                    None => unsafe { timer.as_ref().invalidate() },
                }
            });
            // SAFETY: the block only touches the view through a weak reference on the main thread.
            live.timer = Some(unsafe {
                NSTimer::scheduledTimerWithTimeInterval_repeats_block(INTERVAL, true, &tick)
            });
            drop(live);
            self.refresh();
        }

        #[unsafe(method(pick:))]
        fn pick(&self, _sender: Option<&AnyObject>) {
            let index = self.ivars().parts.popup.indexOfSelectedItem();
            if let (Some(bridge), Ok(index)) = (
                &self.ivars().live.borrow().bridge,
                usize::try_from(index),
            ) {
                bridge.request_select(index);
            }
        }

        #[unsafe(method(openApp:))]
        fn open_app(&self, _sender: Option<&AnyObject>) {
            supervisor::launch(true);
        }
    }
);

fn color(hex: u32) -> Retained<NSColor> {
    let channel = |shift: u32| f64::from((hex >> shift) as u8) / 255.;
    NSColor::colorWithSRGBRed_green_blue_alpha(channel(16), channel(8), channel(0), 1.)
}

fn screen_frame() -> NSRect {
    NSRect::new(
        NSPoint::new(MARGIN, HEIGHT - MARGIN - SCREEN.1),
        NSSize::new(SCREEN.0, SCREEN.1),
    )
}

fn label(mtm: MainThreadMarker, size: f64, bold: bool, hex: u32) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&NSString::new(), mtm);
    let font = if bold {
        NSFont::boldSystemFontOfSize(size)
    } else {
        NSFont::systemFontOfSize(size)
    };
    field.setFont(Some(&font));
    field.setTextColor(Some(&color(hex)));
    field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    field
}

fn place(view: &NSView, x: f64, top: f64, width: f64, height: f64) {
    view.setFrame(NSRect::new(
        NSPoint::new(x, HEIGHT - top - height),
        NSSize::new(width, height),
    ));
}

impl PluginView {
    fn create(mtm: MainThreadMarker, token: Option<Token>) -> Retained<Self> {
        let name = label(mtm, 18., true, 0xcfc9c4);
        let status = label(mtm, 12., false, 0xcfc9c4);
        let caption = label(mtm, 10., true, 0x8a847f);
        caption.setStringValue(&NSString::from_str("FIRMWARE"));
        let popup =
            NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), NSRect::ZERO, false);
        let open = NSButton::initWithFrame(NSButton::alloc(mtm), NSRect::ZERO);
        open.setTitle(&NSString::from_str("Open FM-1 Desktop"));
        open.setBezelStyle(NSBezelStyle::Push);
        open.setHidden(true);
        let parts = Parts {
            name,
            popup,
            status,
            open,
        };
        let live = Live {
            bridge: None,
            app: None,
            library: None,
            names: Vec::new(),
            seq: None,
            link: Link::Connecting,
            pixels: Vec::with_capacity(SCREEN_PIXELS),
            rep: new_rep(),
            timer: None,
        };
        let this = Self::alloc(mtm).set_ivars(Ivars {
            token,
            parts,
            live: RefCell::new(live),
        });
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(WIDTH, HEIGHT));
        // SAFETY: standard NSView initialiser on a freshly allocated, ivar-initialised object.
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        let dark = NSAppearance::appearanceNamed(
            // SAFETY: the constant is a valid appearance name.
            unsafe { NSAppearanceNameDarkAqua },
        );
        view.setAppearance(dark.as_deref());
        let parts = &view.ivars().parts;
        let wide = WIDTH - COLUMN - MARGIN;
        place(&caption, COLUMN, MARGIN, wide, 14.);
        place(&parts.name, COLUMN, MARGIN + 18., wide, 24.);
        place(&parts.popup, COLUMN - 2., MARGIN + 56., wide + 4., 26.);
        place(&parts.status, MARGIN, 250., 300., 18.);
        place(&parts.open, WIDTH - MARGIN - 160., 244., 160., 28.);
        // SAFETY: the target is the view itself, which outlives its own subviews.
        unsafe {
            parts.popup.setTarget(Some(&view));
            parts.popup.setAction(Some(sel!(pick:)));
            parts.open.setTarget(Some(&view));
            parts.open.setAction(Some(sel!(openApp:)));
        }
        for sub in [
            &**caption,
            &**parts.name,
            &**parts.popup,
            &**parts.status,
            &**parts.open,
        ] {
            view.addSubview(sub);
        }
        view.refresh();
        view
    }

    fn refresh(&self) {
        let ivars = self.ivars();
        let Ok(mut live) = ivars.live.try_borrow_mut() else {
            return;
        };
        let now = Instant::now();
        if live.bridge.is_none() {
            live.bridge = Bridge::open().ok();
        }
        let Some(bridge) = live.bridge.take() else {
            live.link = Link::Offline;
            drop(live);
            self.paint();
            return;
        };
        bridge.beat_view();
        let beat = bridge.app_beat();
        let app = live.app.get_or_insert_with(|| Pulse::fresh(beat, now));
        let alive = app.alive(beat, now);
        let owner = bridge.owner();
        live.link = if !alive {
            Link::Offline
        } else if owner.is_none() {
            Link::Connecting
        } else if ivars.token.is_none_or(|token| Some(token) == owner) {
            Link::Playing
        } else {
            Link::Taken
        };
        let current = bridge.current();
        let version = bridge.library_version();
        if live.library != Some((version, current)) {
            if live.library.map(|l| l.0) != Some(version)
                && let Some((_, names)) = bridge.library()
            {
                live.names = names;
                self.fill(&live.names);
            }
            live.library = Some((version, current));
            self.select(&live.names, current);
        }
        let seq = bridge.screen_seq();
        if alive && live.seq != Some(seq) {
            let Live { pixels, .. } = &mut *live;
            if bridge.read_screen(pixels) == Some(seq) {
                live.seq = Some(seq);
                fill_rep(&mut live);
            }
        }
        live.bridge = Some(bridge);
        drop(live);
        self.paint();
    }

    fn fill(&self, names: &[String]) {
        let popup = &self.ivars().parts.popup;
        popup.removeAllItems();
        let Some(menu) = popup.menu() else { return };
        for name in names {
            // SAFETY: a nil action is valid for a menu item.
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(self.mtm()),
                    &NSString::from_str(name),
                    None,
                    &NSString::new(),
                )
            };
            menu.addItem(&item);
        }
    }

    fn select(&self, names: &[String], current: Option<usize>) {
        let parts = &self.ivars().parts;
        match current.filter(|i| *i < names.len()) {
            Some(i) => {
                parts.popup.selectItemAtIndex(i as isize);
                parts.name.setStringValue(&NSString::from_str(&names[i]));
            }
            None => {
                parts.popup.selectItemAtIndex(-1);
                parts
                    .name
                    .setStringValue(&NSString::from_str("No firmware"));
            }
        }
    }

    fn paint(&self) {
        let parts = &self.ivars().parts;
        let live = self.ivars().live.borrow();
        let (text, hex) = match live.link {
            Link::Playing => ("Playing through FM-1 Desktop", 0xcfc9c4),
            Link::Connecting => ("Connecting…", 0x8a847f),
            Link::Offline => ("FM-1 Desktop isn't running", 0xff6a3d),
            Link::Taken => ("Another FM-1 Desktop instance is playing", 0xff6a3d),
        };
        parts.status.setStringValue(&NSString::from_str(text));
        parts.status.setTextColor(Some(&color(hex)));
        parts.open.setHidden(live.link != Link::Offline);
        parts
            .popup
            .setEnabled(live.link != Link::Offline && !live.names.is_empty());
        if live.link == Link::Offline {
            parts
                .name
                .setStringValue(&NSString::from_str("FM-1 Desktop"));
        }
        drop(live);
        self.setNeedsDisplayInRect(screen_frame());
    }
}

fn new_rep() -> Option<Retained<NSBitmapImageRep>> {
    // SAFETY: null planes ask AppKit to allocate the pixel storage.
    unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            SCREEN_WIDTH as isize,
            SCREEN_HEIGHT as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            (SCREEN_WIDTH * 4) as isize,
            32,
        )
    }
}

fn fill_rep(live: &mut Live) {
    let Some(rep) = &live.rep else { return };
    let data = rep.bitmapData();
    if data.is_null() || live.pixels.len() != SCREEN_PIXELS {
        return;
    }
    // SAFETY: the rep owns SCREEN_PIXELS * 4 bytes of tightly packed RGBA.
    let out = unsafe { std::slice::from_raw_parts_mut(data, SCREEN_PIXELS * 4) };
    for (out, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(&live.pixels) {
        let (r, g, b) = ((p >> 11) as u8, ((p >> 5) & 63) as u8, (p & 31) as u8);
        *out = [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2, 255];
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "FM1DesktopAUFactory"]
    struct Factory;

    unsafe impl NSObjectProtocol for Factory {}

    impl Factory {
        #[unsafe(method(interfaceVersion))]
        fn interface_version(&self) -> NSUInteger {
            0
        }

        #[unsafe(method(uiViewForAudioUnit:withSize:))]
        fn ui_view(&self, unit: *mut c_void, _size: NSSize) -> *mut NSView {
            let Some(mtm) = MainThreadMarker::new() else {
                return std::ptr::null_mut();
            };
            let view = PluginView::create(mtm, token_of(unit as usize));
            Retained::autorelease_ptr(Retained::into_super(view))
        }
    }
);
