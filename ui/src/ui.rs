#[cfg(target_arch = "wasm32")]
use crate::web;
use crate::{
    catalog,
    firmware::{Input, Led},
    session::{Status, Tone},
};
use rune::{Anim, App, AppSpec, Cx, El, Key, KeyEvent, Pixels, TextEdit, Tx, el};
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(target_arch = "wasm32")]
use std::sync::{Arc, Mutex};
const LINES: usize = 41;
type Leds = [Led; LINES];
mod browse;
mod chrome;
pub(crate) mod controls;
mod device;
mod dots;
mod finish;
mod gfx;
mod icons;
mod library;
mod parts;
mod record;
pub(crate) mod scene;
mod screen;

#[cfg(target_arch = "wasm32")]
type Arrival = (String, anyhow::Result<Vec<u8>>);

#[cfg(not(target_arch = "wasm32"))]
struct Release {
    url: String,
    version: String,
}
pub(crate) struct State {
    #[cfg(not(target_arch = "wasm32"))]
    release: Option<Release>,
    library: Library,
    player: Player,
    panel: Panel,
    look: Look,
    overlay: Overlay,
    browse: browse::Browse,
    record: record::Record,
    mirror: bool,
    port: String,
    dev: bool,
    #[cfg(not(target_arch = "wasm32"))]
    bridge: Option<crate::native::Bridge>,
}

#[derive(Default)]
struct Library {
    entries: Vec<catalog::Entry>,
    query: TextEdit,
    selected: Option<usize>,
    last_out: Option<usize>,
    grab: Option<Grab>,
    over_slot: bool,
    hover: Option<String>,
    confirm: Option<String>,
    #[cfg(target_arch = "wasm32")]
    arrivals: Arc<Mutex<Vec<Arrival>>>,
}

struct Player {
    status: Status,
    pixels: Pixels,
    has_frame: bool,
    leds: Leds,
    save_error: Option<String>,
}

struct Panel {
    typing: controls::Typing,
    pressed: Option<controls::Button>,
    notes: Vec<(f64, controls::Control)>,
    held: Vec<controls::Control>,
    master: u8,
    angles: [f32; 7],
    wheel: [f32; 7],
}

struct Look {
    finish: usize,
    calm: bool,
    sidebar: bool,
}

#[derive(Default)]
struct Overlay {
    screen: bool,
    menu: Option<Menu>,
}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    Options,
    Finishes,
}

impl Overlay {
    fn back(&mut self) {
        self.menu = match self.menu {
            Some(Menu::Finishes) => Some(Menu::Options),
            _ => None,
        };
    }
}

impl Panel {
    fn release(&mut self) {
        self.notes.clear();
        self.held.clear();
        self.typing.clear();
        self.pressed = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Grab {
    Library(usize),
    Seated(usize),
}

impl Grab {
    pub(crate) fn index(self) -> usize {
        match self {
            Grab::Library(i) | Grab::Seated(i) => i,
        }
    }
}

impl State {
    fn new() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            release: None,
            library: Library::default(),
            browse: Default::default(),
            overlay: Default::default(),
            look: Look {
                finish: 0,
                calm: false,
                sidebar: true,
            },
            mirror: true,
            port: String::new(),
            dev: false,
            record: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            bridge: None,
            player: Player {
                status: Status::new(Tone::Idle, "Ready"),
                pixels: Pixels::new(),
                has_frame: false,
                leds: [Led::Off; LINES],
                save_error: None,
            },
            panel: Panel {
                typing: controls::Typing::default(),
                pressed: None,
                notes: Vec::new(),
                held: Vec::new(),
                master: 127,
                angles: [0.; 7],
                wheel: [0.; 7],
            },
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn send(&self, op: &str, id: i32, value: i32, text: &str) {
        if let Some(b) = &self.bridge {
            b.send(serde_json::json!({"op":op,"id":id,"value":value,"text":text}));
        }
    }
    fn command(&self, op: &str, text: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        self.send(op, 0, 0, text);
        #[cfg(target_arch = "wasm32")]
        let _ = (op, text);
    }
    fn save_prefs(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.send(
            "prefs",
            self.look.finish as i32,
            self.look.calm as i32
                + 2 * self.look.sidebar as i32
                + 4 * self.mirror as i32
                + 8 * self.record.float as i32
                + 16 * self.record.wait as i32,
            &self.record.folder.to_string_lossy(),
        );
    }
    fn toggle_record(&self) {
        self.command("record", "")
    }
    fn toggle_mirror(&mut self) {
        self.mirror = !self.mirror;
        self.save_prefs()
    }
    fn toggle_dev(&self) {
        self.command("developer", "")
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn set_browse(&mut self, on: bool) {
        self.browse.open = on;
        self.command(if on { "hub" } else { "back" }, "")
    }
    fn favorite(&mut self, key: &str) {
        #[cfg(target_arch = "wasm32")]
        if let Some(entry) = self.library.entries.iter_mut().find(|e| e.key == key) {
            entry.favorite = !entry.favorite;
        }
        self.command("favorite", key)
    }
    fn remove(&mut self, key: &str) {
        self.library.confirm = None;
        #[cfg(target_arch = "wasm32")]
        if let Some(i) = self.library.entries.iter().position(|e| e.key == key) {
            if self.library.selected == Some(i) {
                self.eject()
            }
            if let Some(sel) = &mut self.library.selected
                && *sel > i
            {
                *sel -= 1
            }
            self.library.last_out = None;
            self.library.entries.remove(i);
        }
        self.command("remove", key)
    }
    fn clear(&mut self) {
        self.panel.release();
        self.player.has_frame = false;
        self.player.leds = [Led::Off; LINES];
        self.player.save_error = None;
    }
    fn start(&mut self, i: usize) {
        if i >= self.library.entries.len() {
            return;
        }
        self.clear();
        self.library.selected = Some(i);
        self.player.status = Status::new(Tone::Idle, "Starting firmware…");
        let entry = &self.library.entries[i];
        #[cfg(target_arch = "wasm32")]
        web::fm1_start(&entry.bytes);
        #[cfg(not(target_arch = "wasm32"))]
        self.command("start", &entry.key);
    }
    fn eject(&mut self) {
        self.clear();
        self.library.last_out = self.library.selected.take();
        self.overlay.screen = false;
        self.player.status = Status::new(Tone::Idle, "Stopped");
        #[cfg(target_arch = "wasm32")]
        web::fm1_stop();
        self.command("eject", "");
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn import(&self, files: Vec<PathBuf>) {
        for path in files {
            self.command("import", &path.to_string_lossy())
        }
    }
    fn event(&self, e: Input) {
        let (kind, id, v) = match e {
            Input::Key { id, down } => (0, id, down as i32),
            Input::Button { id, down } => (1, id, down as i32),
            Input::Encoder { id, steps } => (2, id, steps as i32),
            Input::Master(m) => (3, m as i32, 0),
        };
        #[cfg(not(target_arch = "wasm32"))]
        self.send("input", kind, v, &id.to_string());
        #[cfg(target_arch = "wasm32")]
        web::fm1_input(kind, id, v);
    }
    fn show_frame(&mut self, leds: &[u8], pixels: Vec<u8>) {
        for (dest, &value) in self.player.leds.iter_mut().zip(leds) {
            *dest = match value {
                2 => Led::Lit,
                1 => Led::Glow,
                _ => Led::Off,
            };
        }
        if pixels.len() == 240 * 240 * 4 {
            self.player.pixels.set(240, 240, pixels);
            self.player.has_frame = true;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn receive(&mut self) -> bool {
        let Some((v, pixels)) = self.bridge.as_ref().and_then(|b| b.take()) else {
            return false;
        };
        let string = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
        if v["clear"] == true {
            self.clear()
        }
        if let Some(entries) = v["entries"].as_array() {
            self.library.entries = entries
                .iter()
                .map(|e| catalog::Entry {
                    name: e["name"].as_str().unwrap().into(),
                    key: e["key"].as_str().unwrap().into(),
                    favorite: e["favorite"] == true,
                    update: e["update"] == true,
                })
                .collect();
        }
        if let Some(items) = v["items"].as_array() {
            self.browse.items = items.clone()
        }
        self.browse.open = v["hub"] == true;
        self.browse.busy = string("busy");
        self.library.selected = self
            .library
            .entries
            .iter()
            .position(|e| e.key == v["selected"]);
        if let Some(p) = v["prefs"].as_object() {
            self.look.finish = finish::by_name(p["finish"].as_str().unwrap_or_default());
            self.look.calm = p["reduceMotion"] == true;
            self.look.sidebar = p["library"] == true;
            self.mirror = p["mirror"] == true;
            self.record.folder = p["recordFolder"].as_str().unwrap_or_default().into();
            self.record.float = p["recordFloat"] == true;
            self.record.wait = p["recordWaitForSound"] == true;
        }
        self.dev = v["dev"] == true;
        if !string("latest").is_empty() {
            self.release = Some(Release {
                url: string("url"),
                version: string("latest"),
            });
        }
        self.port = string("port");
        self.record.running = v["running"] == true;
        self.record.ms = v["ms"].as_u64().unwrap_or_default();
        self.record.active = v["recording"] == true;
        self.record.saved = string("saved").into();
        let error = string("error");
        self.player.save_error = (!error.is_empty()).then(|| error.clone());
        self.player.status = if error.is_empty() {
            Status::new(Tone::Idle, string("status"))
        } else {
            Status::new(Tone::Fault, error)
        };
        let leds = string("leds")
            .bytes()
            .skip(1)
            .step_by(2)
            .map(|b| b - b'0')
            .collect::<Vec<_>>();
        self.show_frame(&leds, pixels);
        true
    }
    #[cfg(target_arch = "wasm32")]
    fn receive(&mut self) -> bool {
        let arrivals = std::mem::take(&mut *self.library.arrivals.lock().unwrap());
        let mut changed = !arrivals.is_empty();
        for (name, result) in arrivals {
            match result {
                Ok(bytes) => {
                    let key = format!("{}:{}", name, self.library.entries.len());
                    self.library.entries.push(catalog::Entry {
                        name,
                        key,
                        bytes,
                        ..Default::default()
                    });
                    self.start(self.library.entries.len() - 1);
                }
                Err(e) => self.player.save_error = Some(e.to_string()),
            }
        }
        let error = web::fm1_error();
        if !error.is_empty() {
            self.player.status = Status::new(Tone::Fault, &error);
            self.player.save_error = Some(error);
            changed = true
        }
        let frame = web::fm1_frame();
        if frame.len() == 41 + 240 * 240 * 4 {
            self.show_frame(&frame[..41], frame[41..].to_vec());
            changed = true
        }
        changed
    }
    fn set_library(&mut self, on: bool) {
        self.look.sidebar = on;
        self.save_prefs();
    }
    fn end_grab(&mut self) {
        self.library.grab = None;
        self.library.over_slot = false;
    }
    #[cfg(target_arch = "wasm32")]
    fn import_handles(&mut self, files: Vec<rune::FileHandle>) {
        let arrivals = self.library.arrivals.clone();
        wasm_bindgen_futures::spawn_local(async move {
            for file in files {
                let name = std::path::Path::new(file.name())
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let bytes = file.read().await.map_err(anyhow::Error::from);
                arrivals.lock().unwrap().push((name, bytes));
            }
        });
    }
    fn pulse(&mut self, control: controls::Control, tx: &mut Tx) {
        self.event(control.input(true));
        let due = tx.clock() + 0.15;
        self.panel.notes.retain(|&(_, c)| c != control);
        self.panel.notes.push((due, control));
        tx.wake_at(due);
    }
    fn hold(&mut self, control: controls::Control, down: bool) {
        self.event(control.input(down));
        self.panel.held.retain(|&h| h != control);
        if down {
            self.panel.held.push(control);
        }
    }
    fn down(&self, control: controls::Control) -> bool {
        self.panel.held.contains(&control) || self.panel.notes.iter().any(|&(_, c)| c == control)
    }
    fn turn(&mut self, id: usize, steps: i32) {
        if steps == 0 {
            return;
        }
        self.spin(id, steps);
        self.event(Input::Encoder {
            id: id as i32,
            steps: steps as f32,
        });
    }
    fn spin(&mut self, id: usize, steps: i32) {
        if let Some(angle) = self.panel.angles.get_mut(id) {
            *angle += steps as f32 * std::f32::consts::TAU / 24.;
        }
    }
}
fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut next = Vec::new();
    let mut released = false;
    for (at, control) in std::mem::take(&mut s.panel.notes) {
        if at <= now {
            s.event(control.input(false));
            released = true;
        } else {
            next.push((at, control));
        }
    }
    s.panel.notes = next;
    if let Some(due) = s.panel.notes.iter().map(|e| e.0).min_by(f64::total_cmp) {
        tx.wake_at(due);
    }
    #[cfg(target_arch = "wasm32")]
    tx.wake_at(now + 0.016);
    s.receive() || released
}
fn over_slot(desk: &scene::Desk, at: [f32; 2]) -> bool {
    let [x, y] = desk.unproject(at, 0.);
    (x - scene::slot_x()).abs() < scene::CART_W * 0.85 && (-60. ..24.).contains(&y)
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    if s.look.calm {
        cx.reduced_motion(true);
    }
    let f = &finish::FINISHES[s.look.finish];
    let window = cx.window_size();
    let side = if s.look.sidebar { library::WIDTH } else { 0. };
    let desk = scene::Desk::fit([side, 0., (window.0 - side).max(1.), window.1]);
    let [dx, dy, dw, dh] = desk.rect;
    let insets = cx.chrome_insets();
    let band = library::BAND;
    let mut root = el()
        .key("root")
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .size(window.0, window.1)
        .fill(finish::c(parts::DESK))
        .child(
            rune::effect(gfx::DESK)
                .key("desk")
                .effect_data([desk.origin[0], desk.origin[1], desk.ppm, 0.])
                .absolute(dx, dy)
                .size(dw, dh),
        )
        .child(device::print(s, f, &desk, window))
        .child(device::labels(s))
        .child(el().absolute(dx, 0.).size(dw, band).window_drag())
        .children(device::controls(s, &desk))
        .child(chrome::status(s))
        .children(chrome::corner(s, [dx + dw, window.1]));
    if s.look.sidebar {
        root = root.child(library::library(s, window.1));
    }
    let toggle_x = if s.look.sidebar {
        library::WIDTH - library::INSET - library::TOGGLE
    } else if insets.leading > 0. {
        insets.leading + library::INSET
    } else {
        library::INSET
    };
    root = root
        .child(
            el().key("sidebar-toggle-slot")
                .absolute(toggle_x, (band - parts::BUTTON_H) / 2.)
                .child(library::toggle(s.look.sidebar)),
        )
        .child(
            el().key("menu-slot")
                .absolute(
                    dx + dw - library::TOGGLE - library::INSET - insets.trailing,
                    (band - parts::BUTTON_H) / 2.,
                )
                .child(chrome::menu_button(s)),
        )
        .child(record::cluster(
            s,
            dx + dw - library::TOGGLE - 2. * library::INSET - insets.trailing,
        ));
    if s.overlay.menu.is_some() {
        root = root.child(chrome::menu(
            s,
            [dx + dw - library::INSET - insets.trailing, band - 4.],
            window,
        ));
    }
    if s.overlay.screen {
        root = root.child(screen::screen(s, window));
    }
    #[cfg(not(target_arch = "wasm32"))]
    let root = root.on_drop_files(|s: &mut State, files, _| s.import(files.to_vec()));
    #[cfg(target_arch = "wasm32")]
    let root =
        root.on_drop_file_handles(|s: &mut State, files, _| s.import_handles(files.to_vec()));
    root.on_key_up(key_up)
        .on_payload_hover(move |s: &mut State, hover, _| {
            let over = hover.over()
                && hover
                    .point()
                    .is_some_and(|p| over_slot(&desk, [p.window_x, p.window_y]));
            s.library.over_slot = over;
        })
        .on_payload_drop_as(move |s: &mut State, grab: &Grab, p, _| {
            let into = over_slot(&desk, [p.window_x, p.window_y]);
            match *grab {
                Grab::Library(i) if into => s.start(i),
                Grab::Seated(_) if !into => s.eject(),
                _ => (),
            }
            s.end_grab();
        })
}
fn keys(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if key.mods.cmd
        && !key.mods.ctrl
        && !key.mods.alt
        && matches!(&key.key, Key::Text(t) if t.eq_ignore_ascii_case("r"))
    {
        if !tx.key_repeat() {
            s.toggle_record();
        }
        return true;
    }
    if key.mods.cmd || key.mods.ctrl || key.mods.alt {
        return false;
    }
    if matches!(key.key, Key::Escape) && (s.overlay.screen || s.overlay.menu.is_some()) {
        if s.overlay.menu == Some(Menu::Finishes) {
            s.overlay.back();
        } else {
            s.overlay = Overlay::default();
        }
        return true;
    }
    let Some(source) = key_source(&key.key) else {
        return false;
    };
    if let Some(&(_, id)) = parts::DIGITS.iter().find(|&&(d, _)| d == source) {
        tx.focus(parts::encoder_key(id), true);
        return true;
    }
    if tx.key_repeat() {
        return parts::LETTERS.contains(&source) || matches!(source, "z" | "x");
    }
    s.type_key(source, true)
}
fn key_source(key: &Key) -> Option<&'static str> {
    match key {
        Key::Enter => Some("enter"),
        Key::Text(t) => {
            let t = t.to_lowercase();
            [" ", "z", "x"]
                .into_iter()
                .chain(parts::LETTERS)
                .chain(parts::DIGITS.map(|(d, _)| d))
                .find(|k| **k == t)
        }
        _ => None,
    }
}
fn key_up(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    key_source(&key.key).is_some_and(|source| s.type_key(source, false))
}
pub fn run() {
    let spec = AppSpec {
        min_size: Some((900., 600.)),
        #[cfg(not(target_arch = "wasm32"))]
        setup: Some(|s: &mut State, w| {
            if !std::env::args().any(|arg| arg == "--scene" || arg == "--list-scenes") {
                s.bridge = Some(crate::native::Bridge::start(w));
            }
        }),
        poll: Some(poll),
        on_key: Some(keys),
        scenes: &[
            #[cfg(not(target_arch = "wasm32"))]
            ("sloop", |s| {
                let home = std::env::temp_dir().join(format!("fm1-scene-{}", std::process::id()));
                std::fs::create_dir(&home).expect("create isolated scene");
                std::fs::create_dir(home.join("Hub")).unwrap();
                std::fs::write(home.join("Hub/catalog.json"), r#"{"firmwares":[]}"#).unwrap();
                std::fs::write(home.join("Interface.json"), r#"{"starterOffered":true}"#).unwrap();
                let firmware = std::env::var_os("FM1_SLOOP_TEST").expect("Set FM1_SLOOP_TEST");
                s.bridge = Some(crate::native::Bridge::silent(
                    &home,
                    std::path::Path::new(&firmware),
                ));
                let start = std::time::Instant::now();
                while start.elapsed().as_secs() < 10 {
                    if s.receive()
                        && (s.player.save_error.is_some()
                            || (s.player.has_frame && start.elapsed().as_secs() >= 2))
                    {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(4));
                }
                s.bridge.take().unwrap().finish();
                assert!(
                    s.player.has_frame,
                    "No SLOOP frame: {:?}",
                    s.player.save_error
                );
                std::fs::remove_dir_all(home).unwrap();
            }),
            ("empty", |_| {}),
            ("folded", |s| s.look.sidebar = false),
            ("fixture", |s| {
                s.library.entries.push(catalog::Entry {
                    name: "Test Synth".into(),
                    key: "test".into(),
                    ..Default::default()
                });
                s.library.selected = Some(0);
                s.player.leds[12] = Led::Lit;
            }),
        ],
        ..AppSpec::new("FM-1 Desktop", (1280., 800.), State::new, view)
    };
    App::new(spec)
        .titlebar(rune::Titlebar::new(library::BAND))
        .compositor(gfx::DeskGfx::default())
        .run();
}
