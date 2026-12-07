#[cfg(not(target_arch = "wasm32"))]
use crate::au_install;
use crate::{
    bridge, catalog,
    diag::Diag,
    firmware::{self, Input},
    hub, link,
    midi::{Echo, Midi},
    paths,
    session::{Note, Output, Session, Sink, Status, Tone},
    update,
};
use rune::{App, AppSpec, Cx, El, Key, KeyEvent, Pixels, TextEdit, Tx, Waker, el};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering::Relaxed},
};

mod browse;
mod chrome;
pub(crate) mod controls;
mod dev;
mod device;
mod dots;
#[cfg(test)]
mod e2e;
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

pub(crate) struct State {
    library: Library,
    browse: browse::Browse,
    player: Player,
    panel: Panel,
    link: Link,
    look: Look,
    record: record::Record,
    overlay: Overlay,
    dev: Dev,
    update: Arc<Mutex<Option<update::Release>>>,
}

struct Dev {
    diag: Diag,
    seen: u64,
}

#[derive(Default)]
struct Library {
    entries: Vec<catalog::Entry>,
    query: TextEdit,
    selected: Option<usize>,
    last_out: Option<usize>,
    grab: Option<Grab>,
    over_slot: bool,
    favorites: BTreeSet<String>,
    hover: Option<String>,
    confirm: Option<String>,
    #[cfg(target_arch = "wasm32")]
    arrivals: Arc<Mutex<Vec<Arrival>>>,
}

struct Player {
    session: Option<Session>,
    profile: firmware::Profile,
    saves: Option<PathBuf>,
    retiring: Option<Session>,
    wake: Option<Waker>,
    headless: bool,
    status: Status,
    mode: Mode,
    pixels: Pixels,
    device_pixels: Pixels,
    has_device: bool,
    has_frame: bool,
    stage: Option<Stage>,
    parameters: Vec<firmware::Parameter>,
    cuts: u64,
    notes: Vec<Note>,
}

struct Stage {
    size: (u32, u32),
    pixels: Pixels,
}

struct Panel {
    typing: controls::Typing,
    pressed: Option<controls::Button>,
    notes: Vec<(f64, controls::Control)>,
    held: Vec<controls::Control>,
    octave: i32,
    master: u8,
    angles: [f32; 7],
    wheel: [f32; 7],
}

#[derive(Default)]
struct Link {
    midi: Option<Midi>,
    bridge: Option<bridge::Service>,
    bridged: Option<u32>,
    status: crate::midi::Status,
    mirror: bool,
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

impl Player {
    fn clear(&mut self) {
        self.has_frame = false;
        self.has_device = false;
        self.stage = None;
        self.parameters.clear();
        self.mode = Mode::Display;
        self.cuts = 0;
        self.status = Status::new(Tone::Idle, "Stopped");
    }

    fn absorb(&mut self, bridge: Option<&bridge::Service>) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let updates = session.take();
        let cuts = session.meters().underruns.load(Relaxed);
        let mut changed =
            cuts != self.cuts || self.stage.as_ref().map(|stage| stage.size) != updates.stage_size;
        self.cuts = cuts;
        self.stage = updates.stage_size.map(|size| {
            let pixels = self.stage.take().map(|stage| stage.pixels);
            Stage {
                size,
                pixels: pixels.unwrap_or_default(),
            }
        });
        if let (Some(stage), Some(rgba)) = (&mut self.stage, updates.stage) {
            stage.pixels.set(stage.size.0, stage.size.1, rgba);
        }
        if let Some(profile) = updates.profile {
            changed |= profile != self.profile;
            self.profile = profile;
        }
        if let Some(params) = updates.parameters {
            self.parameters = params;
            changed = true;
        }
        self.notes.extend(updates.recording);
        if let Some(status) = updates.status {
            self.status = status;
            changed = true;
        }
        if let Some(rgba) = updates.rgba {
            if let Some(bridge) = bridge {
                bridge.frame(&rgba);
            }
            changed |= !self.has_frame;
            self.pixels
                .set(firmware::WIDTH as u32, firmware::HEIGHT as u32, rgba);
            self.has_frame = true;
        }
        if let Some(rgba) = updates.device {
            changed = true;
            self.device_pixels
                .set(link::SIDE as u32, link::SIDE as u32, rgba);
            self.has_device = true;
        }
        changed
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

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Mode {
    Display,
    Stage,
    Parameters,
}

const PREF_FINISH: &str = "finish";
const PREF_CALM: &str = "reduceMotion";
const PREF_LIBRARY: &str = "library";
const PREF_MIRROR: &str = "mirror";
const PREF_LAST: &str = "lastFirmware";
const PREF_STARTER: &str = "starterOffered";

impl State {
    fn new() -> Self {
        let prefs = paths::prefs();
        let favorites = catalog::favorites(paths::home());
        Self {
            library: Library {
                entries: catalog::list(paths::home(), &favorites),
                favorites,
                ..Library::default()
            },
            browse: browse::Browse::load(),
            player: Player {
                session: None,
                profile: firmware::Profile::default(),
                saves: None,
                retiring: None,
                wake: None,
                headless: false,
                status: Status::new(Tone::Idle, "Ready"),
                mode: Mode::Display,
                pixels: Pixels::new(),
                device_pixels: Pixels::new(),
                has_device: false,
                has_frame: false,
                stage: None,
                parameters: Vec::new(),
                cuts: 0,
                notes: Vec::new(),
            },
            panel: Panel {
                typing: controls::Typing::default(),
                pressed: None,
                notes: Vec::new(),
                held: Vec::new(),
                octave: 0,
                master: 127,
                angles: [0.; 7],
                wheel: [0.; 7],
            },
            link: Link {
                mirror: prefs.get::<bool>(PREF_MIRROR).unwrap_or(true),
                ..Link::default()
            },
            look: Look {
                finish: prefs
                    .get::<String>(PREF_FINISH)
                    .map_or(0, |n| finish::by_name(&n)),
                calm: prefs.get::<bool>(PREF_CALM).unwrap_or(false),
                sidebar: prefs.get::<bool>(PREF_LIBRARY).unwrap_or(true),
            },
            record: record::Record::load(&prefs),
            overlay: Overlay::default(),
            dev: Dev {
                diag: dev::diag(),
                seen: 0,
            },
            update: Arc::default(),
        }
    }
    fn save_prefs(&self) {
        if self.player.headless {
            return;
        }
        let name = finish::FINISHES[self.look.finish].name;
        let calm = self.look.calm;
        let library = self.look.sidebar;
        let mirror = self.link.mirror;
        let last = self
            .library
            .selected
            .and_then(|i| self.library.entries.get(i))
            .map(|entry| entry.key.clone());
        let record = self.record.clone();
        let write = move || {
            let mut prefs = paths::prefs();
            let _ = prefs.set(PREF_FINISH, name);
            let _ = prefs.set(PREF_CALM, &calm);
            let _ = prefs.set(PREF_LIBRARY, &library);
            let _ = prefs.set(PREF_MIRROR, &mirror);
            if let Some(last) = last {
                let _ = prefs.set(PREF_LAST, &last);
            }
            record.save(&mut prefs);
        };
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(write);
        #[cfg(target_arch = "wasm32")]
        write();
    }
    fn set_library(&mut self, on: bool) {
        self.look.sidebar = on;
        self.save_prefs();
    }
    fn end_grab(&mut self) {
        self.library.grab = None;
        self.library.over_slot = false;
    }
    fn stop(&mut self) {
        self.halt_record();
        if let Some(session) = self.player.session.take() {
            session.cancel();
            self.player.retiring = Some(session);
        }
        if let Some(midi) = &self.link.midi {
            midi.route(None);
        }
        if let Some(bridge) = &self.link.bridge {
            bridge.route(None);
        }
        self.panel.release();
        self.player.clear();
    }
    fn eject(&mut self) {
        self.stop();
        if self.library.selected.is_some() {
            self.library.last_out = self.library.selected.take();
        }
        self.overlay.screen = false;
    }
    fn resume(&mut self) {
        let last = paths::prefs().get::<String>(PREF_LAST);
        if let Some(i) = last.and_then(|key| self.library.entries.iter().position(|e| e.key == key))
        {
            self.start(i);
        }
    }
    fn start(&mut self, i: usize) {
        let keep_display = !self.player.headless && self.player.has_frame;
        if self.library.selected.is_some_and(|j| j != i) {
            self.library.last_out = self.library.selected;
        }
        self.stop();
        self.player.has_frame = keep_display;
        self.library.selected = Some(i);
        let Some(entry) = self.library.entries.get(i) else {
            return;
        };
        let path = entry.path.clone();
        self.save_prefs();
        self.player.profile = if entry.native() {
            firmware::Profile::Fm1
        } else {
            firmware::Profile::Vibe
        };
        self.player.status = Status::new(Tone::Busy, "Starting firmware…");
        let output = self.output();
        if self.player.headless {
            drop(self.player.retiring.take());
            match Session::inline(&path, self.player.saves.as_deref(), self.dev.diag.clone()) {
                Ok(session) => self.player.session = Some(session),
                Err(error) => self.player.status = Status::fault(&error),
            }
            self.player.absorb(None);
        } else if let (Some(wake), Some(midi)) = (self.player.wake.clone(), &self.link.midi) {
            if let Some(bridge) = &self.link.bridge {
                bridge.firmware(&path.file_stem().unwrap_or_default().to_string_lossy());
            }
            let session = Session::start(
                path,
                self.player.retiring.take(),
                output,
                Box::new(midi.display_sink()),
                wake,
                self.dev.diag.clone(),
            );
            midi.route(session.controls());
            if let Some(bridge) = &self.link.bridge {
                bridge.route(session.controls());
            }
            self.player.session = Some(session);
        }
        self.event(Input::Master(self.panel.master));
    }
    fn serve_bridge(&mut self) -> bool {
        let Some(bridge) = &self.link.bridge else {
            return false;
        };
        bridge.library(
            self.library.entries.iter().map(|e| e.name.as_str()),
            self.library.selected,
        );
        let picked = bridge
            .selection()
            .filter(|i| *i < self.library.entries.len());
        if let Some(i) = picked {
            self.start(i);
        }
        picked.is_some()
    }
    fn output(&mut self) -> Output {
        let sink = self.link.bridge.as_ref().and_then(bridge::Service::sink);
        self.link.bridged = sink.as_ref().map(|sink| sink.rate());
        sink.map_or(Output::Device, Output::Bridge)
    }
    fn favorite(&mut self, key: &str) {
        if !self.library.favorites.remove(key) {
            self.library.favorites.insert(key.to_owned());
        }
        self.save_favorites();
        self.relist();
    }
    fn save_favorites(&mut self) {
        if let Err(e) = catalog::save_favorites(paths::home(), &self.library.favorites) {
            self.player.status = Status::fault(&e);
        }
    }
    fn remove(&mut self, key: &str) {
        self.library.confirm = None;
        let Some(i) = self.library.entries.iter().position(|e| e.key == key) else {
            return;
        };
        if self.library.selected == Some(i) {
            self.eject();
        }
        match catalog::remove(paths::home(), &self.library.entries[i]) {
            Ok(()) => {
                if self.library.favorites.remove(key) {
                    self.save_favorites();
                }
                self.browse.reload();
            }
            Err(e) => self.player.status = Status::fault(&e),
        }
        self.relist();
    }
    fn mode(&mut self, mode: Mode) {
        if self.player.mode == mode {
            return;
        }
        if self.player.mode == Mode::Stage || mode == Mode::Stage {
            self.event(Input::ShowStage(mode == Mode::Stage));
        }
        self.player.mode = mode;
    }
    fn import(&mut self, files: Vec<PathBuf>) {
        let imported = files
            .iter()
            .map(|file| catalog::import(paths::home(), file))
            .collect();
        self.imported(imported);
    }
    #[cfg(target_arch = "wasm32")]
    fn import_handles(&mut self, files: Vec<rune::FileHandle>) {
        let arrivals = self.library.arrivals.clone();
        let wake = self.player.wake.clone();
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
            if let Some(wake) = wake {
                wake();
            }
        });
    }
    #[cfg(target_arch = "wasm32")]
    fn settle_imports(&mut self) -> bool {
        let arrivals = std::mem::take(&mut *self.library.arrivals.lock().unwrap());
        if arrivals.is_empty() {
            return false;
        }
        let imported = arrivals
            .into_iter()
            .map(|(name, bytes)| {
                bytes.and_then(|bytes| catalog::import_bytes(paths::home(), &name, &bytes))
            })
            .collect();
        self.imported(imported);
        true
    }
    fn imported(&mut self, results: Vec<anyhow::Result<PathBuf>>) {
        let mut last = None;
        let mut error = None;
        for result in results {
            match result {
                Ok(path) => last = Some(path),
                Err(e) => error = Some(Status::fault(&e)),
            }
        }
        self.relist();
        if let Some(i) = last.and_then(|path| {
            self.library
                .entries
                .iter()
                .position(|entry| entry.path.file_name() == path.file_name())
        }) {
            self.start(i);
        }
        if let Some(error) = error {
            self.player.status = error;
        }
    }
    fn event(&mut self, e: Input) {
        if let Some(s) = &mut self.player.session {
            s.event(e);
        }
        if self.player.headless {
            self.player.absorb(None);
        }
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
    fn lit(&self, control: controls::Control) -> bool {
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
    fn show(&mut self, echo: Echo) {
        let native = self.player.profile == firmware::Profile::Fm1;
        let mut press = |control, down| {
            self.panel.held.retain(|&h| h != control);
            if down {
                self.panel.held.push(control);
            }
        };
        match echo {
            Echo::Note(note, down) if native => {
                let key = note - controls::KEY0 - 12 * self.panel.octave;
                if (0..27).contains(&key) {
                    press(controls::Control::Key(key), down);
                }
            }
            Echo::Turn(id, steps) => self.spin(id, steps),
            Echo::Button(id, down) => press(controls::Control::Button(id), down),
            Echo::Note(note, down) => press(controls::Control::Note(note), down),
            Echo::Master(value) => self.panel.master = value,
            Echo::Octave(octave) => self.panel.octave = octave.clamp(-2, 2),
            Echo::Reset => self.panel.release(),
        }
    }
    fn toggle_mirror(&mut self) {
        self.link.mirror = !self.link.mirror;
        if let Some(midi) = &self.link.midi {
            midi.mirror(self.link.mirror);
        }
        self.save_prefs();
    }
    fn toggle_dev(&mut self) {
        let on = !self.dev.diag.on();
        if let Err(error) = self.dev.diag.set(on) {
            self.player.status = Status::new(
                Tone::Fault,
                format!("Developer mode could not open its event file: {error}"),
            );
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
    let echoes = s.link.midi.as_ref().map(Midi::echoes).unwrap_or_default();
    released |= !echoes.is_empty();
    for echo in echoes {
        s.show(echo);
    }
    if let Some(midi) = &s.link.midi {
        let link = midi.status();
        released |= link != s.link.status;
        s.link.status = link;
        if s.overlay.menu.is_some() && s.link.mirror {
            tx.wake_at(now + 0.5);
        }
    }
    if s.dev.diag.on() {
        let serial = s.dev.diag.digest().serial;
        released |= serial != s.dev.seen;
        s.dev.seen = serial;
        tx.wake_at(now + 0.5);
    }
    if let (Some(bridge), Some(i)) = (&s.link.bridge, s.library.selected)
        && s.player.session.is_some()
    {
        if bridge.attached() != s.link.bridged {
            let output = s.output();
            if let Some(session) = &s.player.session {
                session.switch_output(output);
            }
        }
        if s.player
            .session
            .as_ref()
            .is_some_and(Session::needs_restart)
        {
            s.start(i);
            released = true;
        }
    }
    released |= s.serve_bridge();
    released |= s.settle_hub();
    #[cfg(target_arch = "wasm32")]
    {
        released |= s.settle_imports();
    }
    let absorbed = s.player.absorb(s.link.bridge.as_ref());
    released |= s.settle_record(now, tx);
    absorbed || released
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
        .children(chrome::update(s, [dx + dw, window.1]));
    if s.dev.diag.on() {
        root = root.child(dev::panel(
            s,
            dx + library::GUTTER,
            window.1 - library::GUTTER,
        ));
    }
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
const CHECKERBOARD: usize = 0;
const SYNTH: usize = 1;

fn scene_home() -> std::io::Result<()> {
    let home = std::env::temp_dir().join(format!("fm1-desktop-scenes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let library = home.join("Firmware");
    std::fs::create_dir_all(&library)?;
    for (name, bytes) in firmware::fixtures::LIBRARY {
        std::fs::write(library.join(format!("{name}.wasm")), bytes)?;
    }
    paths::isolate(home);
    Ok(())
}

fn scene(s: &mut State, firmware: Option<usize>) {
    s.player.headless = true;
    if let Some(i) = firmware {
        s.start(i);
    }
}

fn scene_run() -> bool {
    std::env::args().any(|arg| arg == "--scene" || arg.starts_with("--scene="))
}

pub fn run() {
    if scene_run()
        && let Err(error) = scene_home()
    {
        #[expect(clippy::print_stderr, reason = "headless scene runs are command-line")]
        {
            eprintln!("Could not prepare the scene library: {error}");
        }
        std::process::exit(1);
    }
    let spec = AppSpec {
        min_size: Some((900., 600.)),
        setup: Some(|s: &mut State, w| {
            let midi = Midi::start(s.dev.diag.clone());
            let wake = w.clone();
            midi.on_echo(move || wake());
            if !scene_run() {
                #[cfg(not(target_arch = "wasm32"))]
                au_install::install_in_background(s.dev.diag.clone());
                let wake = w.clone();
                s.link.bridge = bridge::Service::start(s.dev.diag.clone(), move || wake()).ok();
                midi.mirror(s.link.mirror);
            }
            s.player.wake = Some(w);
            s.link.midi = Some(midi);
            if !scene_run() {
                s.resume();
                let mut prefs = paths::prefs();
                if s.library.entries.is_empty() && prefs.get::<bool>(PREF_STARTER) != Some(true) {
                    let _ = prefs.set(PREF_STARTER, &true);
                    s.get_starter();
                } else if hub::stale(paths::home()) {
                    s.refresh_hub();
                }
            }
            if !scene_run() && !update::disabled() {
                let (found, diag) = (s.update.clone(), s.dev.diag.clone());
                let wake = s.player.wake.clone();
                std::thread::spawn(move || {
                    let release = update::check(paths::home(), env!("CARGO_PKG_VERSION"), &diag);
                    if release.is_some() {
                        *found.lock().unwrap() = release;
                        if let Some(wake) = wake {
                            wake();
                        }
                    }
                });
            }
        }),
        poll: Some(poll),
        on_key: Some(keys),
        scenes: &[
            ("fixture", |s| scene(s, Some(SYNTH))),
            ("keylit", |s| {
                scene(s, Some(SYNTH));
                s.panel.octave = 1;
                s.panel.held.push(controls::Control::Note(s.key_pitch(9)));
                s.panel.held.push(controls::Control::Note(s.key_pitch(1)));
                s.panel
                    .held
                    .push(controls::Control::Button(controls::Button::Save.id()));
            }),
            ("calm", |s| {
                s.look.calm = true;
                scene(s, Some(SYNTH));
            }),
            ("empty", |s| scene(s, None)),
            ("recording", |s| {
                scene(s, Some(SYNTH));
                s.record.take =
                    record::Take::On(s.record.folder.join("Test Synth 2026-12-06 142530.wav"));
                if let Some(session) = &s.player.session {
                    session.meters().recorded_ms.store(83_400, Relaxed);
                }
            }),
            ("saved", |s| {
                scene(s, Some(SYNTH));
                s.record.take =
                    record::Take::Saved(s.record.folder.join("Test Synth 2026-12-06 142530.wav"));
            }),
            ("white-blue", |s| {
                s.look.finish = 1;
                scene(s, Some(CHECKERBOARD));
            }),
            ("parameters", |s| {
                scene(s, Some(SYNTH));
                s.mode(Mode::Parameters);
                s.overlay.screen = true;
            }),
            ("stage", |s| {
                scene(s, Some(SYNTH));
                s.mode(Mode::Stage);
                s.overlay.screen = true;
            }),
            ("screen", |s| {
                scene(s, Some(SYNTH));
                s.overlay.screen = true;
            }),
            ("menu", |s| {
                scene(s, Some(SYNTH));
                s.overlay.menu = Some(Menu::Options);
            }),
            ("finishes", |s| {
                scene(s, Some(SYNTH));
                s.overlay.menu = Some(Menu::Finishes);
            }),
            ("library", |s| {
                s.library.favorites.insert("Test Synth.wasm".into());
                s.relist();
                s.library.hover = Some("Test Synth.wasm".into());
                s.library.confirm = Some("Checkerboard.wasm".into());
                scene(s, Some(0));
            }),
            ("hub", |s| {
                s.library.favorites.insert("zp12".into());
                s.browse = browse::Browse::demo();
                scene(s, None);
            }),
            ("icon", |s| {
                s.look.finish = 2;
                s.look.sidebar = false;
                s.look.calm = true;
                scene(s, None);
            }),
            ("folded", |s| {
                s.look.sidebar = false;
                scene(s, Some(SYNTH));
            }),
        ],
        ..AppSpec::new("FM-1 Desktop", (1280., 800.), State::new, view)
    };
    App::new(spec)
        .titlebar(rune::Titlebar::new(library::BAND))
        .compositor(gfx::DeskGfx::default())
        .run();
}
