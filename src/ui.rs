use crate::{
    catalog,
    firmware::{self, Event, Firmware},
    midi::{Echo, Midi},
    session::{Session, Status, Tone},
};
use rune::{App, AppSpec, Cx, El, Key, KeyEvent, Pixels, TextEdit, Tx, Waker, el, prefs::Prefs};
use std::{path::PathBuf, sync::atomic::Ordering::Relaxed};

mod chrome;
mod controls;
mod device;
mod finish;
mod gfx;
mod library;
mod parts;
mod scene;
mod screen;

pub(crate) struct State {
    paths: Vec<catalog::Entry>,
    query: TextEdit,
    selected: Option<usize>,
    pixels: Pixels,
    stage_pixels: Pixels,
    stage_size: Option<(u32, u32)>,
    parameters: Vec<firmware::Parameter>,
    mode: Mode,
    has_frame: bool,
    status: Status,
    wake: Option<Waker>,
    session: Option<Session>,
    retiring: Option<Session>,
    midi: Option<Midi>,
    link: crate::midi::Status,
    mirror: bool,
    shift: bool,
    notes: Vec<(f64, i32, i32)>,
    cuts: u64,
    headless: bool,
    fixture: Option<Firmware>,
    angles: [f32; 7],
    wheel: [f32; 7],
    held: Vec<(i32, i32)>,
    typing: controls::Typing,
    finish: usize,
    calm: bool,
    octave: i32,
    master: u8,
    f_layer: bool,
    glo_down: Option<f64>,
    grab: Option<Grab>,
    over_slot: bool,
    last_out: Option<usize>,
    library: bool,
    screen_open: bool,
    menu_open: bool,
    finish_menu: bool,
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

fn prefs_path() -> PathBuf {
    catalog::root().join("Interface.json")
}

impl State {
    fn new() -> Self {
        let prefs = Prefs::at(prefs_path());
        Self {
            paths: catalog::list(),
            query: TextEdit::default(),
            selected: None,
            pixels: Pixels::new(),
            stage_pixels: Pixels::new(),
            stage_size: None,
            parameters: Vec::new(),
            mode: Mode::Display,
            has_frame: false,
            status: Status::new(Tone::Idle, "Ready"),
            wake: None,
            session: None,
            retiring: None,
            midi: None,
            link: crate::midi::Status::default(),
            mirror: false,
            shift: false,
            notes: Vec::new(),
            cuts: 0,
            headless: false,
            fixture: None,
            angles: [0.; 7],
            wheel: [0.; 7],
            held: Vec::new(),
            typing: controls::Typing::default(),
            finish: prefs
                .get::<String>(PREF_FINISH)
                .map_or(0, |n| finish::by_name(&n)),
            calm: prefs.get::<bool>(PREF_CALM).unwrap_or(false),
            octave: 0,
            master: 100,
            f_layer: false,
            glo_down: None,
            grab: None,
            over_slot: false,
            last_out: None,
            library: prefs.get::<bool>(PREF_LIBRARY).unwrap_or(true),
            screen_open: false,
            menu_open: false,
            finish_menu: false,
        }
    }
    fn save_look(&self) {
        if self.headless {
            return;
        }
        let name = finish::FINISHES[self.finish].name;
        let calm = self.calm;
        let library = self.library;
        std::thread::spawn(move || {
            let mut prefs = Prefs::at(prefs_path());
            let _ = prefs.set(PREF_FINISH, name);
            let _ = prefs.set(PREF_CALM, &calm);
            let _ = prefs.set(PREF_LIBRARY, &library);
        });
    }
    fn set_library(&mut self, on: bool) {
        self.library = on;
        self.save_look();
    }
    fn end_grab(&mut self) {
        self.grab = None;
        self.over_slot = false;
    }
    fn stop(&mut self) {
        if let Some(session) = self.session.take() {
            session.cancel();
            self.retiring = Some(session);
        }
        if let Some(midi) = &self.midi {
            midi.route(None);
        }
        self.notes.clear();
        self.held.clear();
        self.typing.clear();
        self.fixture = None;
        self.shift = false;
        self.f_layer = false;
        self.glo_down = None;
        self.has_frame = false;
        self.stage_size = None;
        self.stage_pixels = Pixels::new();
        self.parameters.clear();
        self.mode = Mode::Display;
        self.cuts = 0;
        self.status = Status::new(Tone::Idle, "Stopped");
    }
    fn eject(&mut self) {
        self.stop();
        if self.selected.is_some() {
            self.last_out = self.selected.take();
        }
        self.screen_open = false;
    }
    fn start(&mut self, i: usize) {
        let keep_display = !self.headless && self.has_frame;
        if self.selected.is_some_and(|j| j != i) {
            self.last_out = self.selected;
        }
        self.stop();
        self.has_frame = keep_display;
        self.selected = Some(i);
        let Some(path) = self.paths.get(i).map(|entry| entry.path.clone()) else {
            return;
        };
        self.status = Status::new(Tone::Busy, "Starting firmware…");
        if self.headless {
            match catalog::bytes(&path)
                .and_then(|bytes| Firmware::boot(&bytes, &PathBuf::new(), 48000))
            {
                Ok(fw) => {
                    self.fixture = Some(fw);
                    self.status = Status::new(Tone::Running, "Firmware loaded");
                    if let Err(error) = self.refresh_fixture() {
                        self.status = Status::fault(&error);
                    }
                }
                Err(error) => self.status = Status::fault(&error),
            }
        } else if let (Some(wake), Some(midi)) = (self.wake.clone(), &self.midi) {
            let session = Session::start(
                path,
                self.retiring.take(),
                Box::new(midi.display_sink()),
                move || wake(),
            );
            midi.route(Some(session.controls()));
            self.session = Some(session);
        }
    }
    fn mode(&mut self, mode: Mode) {
        if self.mode == mode {
            return;
        }
        if self.mode == Mode::Stage || mode == Mode::Stage {
            self.event(Event(19, if mode == Mode::Stage { 8 } else { 9 }, 0, 0., 0));
        }
        self.mode = mode;
    }
    fn set_pixels(&mut self, rgba: Vec<u8>) {
        self.pixels
            .set(firmware::WIDTH as u32, firmware::HEIGHT as u32, rgba);
        self.has_frame = true;
    }
    fn import(&mut self, files: Vec<PathBuf>) {
        let mut last = None;
        let mut error = None;
        for file in files {
            match catalog::import(&file) {
                Ok(path) => last = Some(path),
                Err(e) => error = Some(Status::fault(&e)),
            }
        }
        self.paths = catalog::list();
        if let Some(i) = last.and_then(|path| {
            self.paths
                .iter()
                .position(|entry| entry.path.file_name() == path.file_name())
        }) {
            self.start(i);
        }
        if let Some(error) = error {
            self.status = error;
        }
    }
    fn refresh_fixture(&mut self) -> anyhow::Result<()> {
        let Some(fw) = self.fixture.as_mut() else {
            return Ok(());
        };
        let picture = fw.picture()?;
        self.stage_size = fw.stage_size();
        self.parameters = fw.parameters()?;
        if let (Some((w, h)), Some(stage)) = (self.stage_size, picture.stage) {
            self.stage_pixels.set(w, h, firmware::rgba(&stage));
        }
        self.set_pixels(firmware::rgba(&picture.screen));
        Ok(())
    }
    fn event(&mut self, e: Event) {
        if let Some(s) = &self.session {
            s.event(e);
        }
        if let Some(fw) = &mut self.fixture {
            let result = fw.event(e).and_then(|_| self.refresh_fixture());
            if let Err(error) = result {
                self.status = Status::fault(&error);
            }
        }
    }
    fn pulse(&mut self, kind: i32, id: i32, tx: &mut Tx) {
        self.event(Event(kind, id, 1, if kind == 3 { 0. } else { 0.8 }, 0));
        let due = tx.clock() + 0.15;
        self.notes.retain(|&(_, k, i)| k != kind || i != id);
        self.notes.push((due, kind, id));
        tx.wake_at(due);
    }
    fn hold(&mut self, kind: i32, id: i32, down: bool) {
        let velocity = if down && kind != 3 { 0.8 } else { 0. };
        self.event(Event(kind, id, i32::from(down), velocity, 0));
        self.held.retain(|&h| h != (kind, id));
        if down {
            self.held.push((kind, id));
        }
    }
    fn lit(&self, kind: i32, id: i32) -> bool {
        self.held.contains(&(kind, id)) || self.notes.iter().any(|&(_, k, i)| (k, i) == (kind, id))
    }
    fn turn(&mut self, id: usize, steps: i32) {
        if steps == 0 {
            return;
        }
        self.spin(id, steps);
        self.event(Event(4, id as i32, 0, steps as f32, 0));
    }
    fn spin(&mut self, id: usize, steps: i32) {
        if let Some(angle) = self.angles.get_mut(id) {
            *angle += steps as f32 * std::f32::consts::TAU / 24.;
        }
    }
    fn show(&mut self, echo: Echo) {
        let mut press = |kind, id, down| {
            self.held.retain(|&h| h != (kind, id));
            if down {
                self.held.push((kind, id));
            }
        };
        match echo {
            Echo::Turn(id, steps) => self.spin(id, steps),
            Echo::Button(id, down) => press(3, id, down),
            Echo::Note(note, down) => press(controls::MIDI_NOTE, note, down),
            Echo::Reset => {
                self.held.clear();
                self.typing.clear();
            }
        }
    }
    fn toggle_mirror(&mut self) {
        self.mirror = !self.mirror;
        if let Some(midi) = &self.midi {
            midi.mirror(self.mirror);
        }
    }
    fn toggle_shift(&mut self) {
        self.shift = !self.shift;
        self.event(Event(3, 6, i32::from(self.shift), 0., 0));
    }
}
fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut next = Vec::new();
    let mut released = false;
    for (at, kind, id) in std::mem::take(&mut s.notes) {
        if at <= now {
            s.event(if kind == controls::MIDI_NOTE {
                controls::note_off(id)
            } else {
                Event(kind, id, 0, 0., 0)
            });
            released = true;
        } else {
            next.push((at, kind, id));
        }
    }
    s.notes = next;
    if let Some(due) = s.notes.iter().map(|e| e.0).min_by(f64::total_cmp) {
        tx.wake_at(due);
    }
    let echoes = s.midi.as_ref().map(Midi::echoes).unwrap_or_default();
    released |= !echoes.is_empty();
    for echo in echoes {
        s.show(echo);
    }
    if let Some(midi) = &s.midi {
        let link = midi.status();
        released |= link != s.link;
        s.link = link;
        if s.menu_open && s.mirror {
            tx.wake_at(now + 0.5);
        }
    }
    let Some(session) = &s.session else {
        return released;
    };
    let (pixels, status, stage_size, stage, params) = {
        let mut u = session.updates.lock().unwrap();
        (
            u.rgba.take(),
            u.status.take(),
            u.stage_size,
            u.stage.take(),
            u.parameters.take(),
        )
    };
    let cuts = session.underruns.load(Relaxed);
    let mut changed = released || cuts != s.cuts || s.stage_size != stage_size;
    s.stage_size = stage_size;
    if let (Some((w, h)), Some(rgba)) = (stage_size, stage) {
        s.stage_pixels.set(w, h, rgba);
    }
    if let Some(params) = params {
        s.parameters = params;
        changed = true;
    }
    s.cuts = cuts;
    if let Some(status) = status {
        s.status = status;
        changed = true;
    }
    if let Some(pixels) = pixels {
        changed |= !s.has_frame;
        s.set_pixels(pixels);
    }
    changed
}
fn over_slot(desk: &scene::Desk, at: [f32; 2]) -> bool {
    let [x, y] = desk.unproject(at, 0.);
    (x - scene::slot_x()).abs() < scene::CART_W * 0.85 && (-60. ..24.).contains(&y)
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    if s.calm {
        cx.reduced_motion(true);
    }
    let f = &finish::FINISHES[s.finish];
    let window = cx.window_size();
    let side = if s.library { library::WIDTH } else { 0. };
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
        .child(chrome::status(s));
    if s.library {
        root = root.child(library::library(s, window.1));
    }
    let toggle_x = if s.library {
        library::WIDTH - library::INSET - library::TOGGLE
    } else if insets.leading > 0. {
        insets.leading + library::INSET
    } else {
        library::INSET
    };
    root = root
        .child(
            el().absolute(toggle_x, (band - parts::BUTTON_H) / 2.)
                .child(library::toggle(s.library)),
        )
        .child(
            el().absolute(
                dx + dw - library::TOGGLE - library::INSET - insets.trailing,
                (band - parts::BUTTON_H) / 2.,
            )
            .child(chrome::menu_button(s)),
        );
    if s.menu_open {
        root = root.child(chrome::menu(
            s,
            [dx + dw - library::INSET - insets.trailing, band - 4.],
            window,
        ));
    }
    if s.screen_open {
        root = root.child(screen::screen(s, window));
    }
    root.on_key_up(key_up)
        .on_drop_files(|s: &mut State, files, _| s.import(files.to_vec()))
        .on_payload_hover(move |s: &mut State, hover, _| {
            let over = hover.over()
                && hover
                    .point()
                    .is_some_and(|p| over_slot(&desk, [p.window_x, p.window_y]));
            s.over_slot = over;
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
    if key.mods.cmd || key.mods.ctrl || key.mods.alt {
        return false;
    }
    if matches!(key.key, Key::Escape) && (s.screen_open || s.menu_open) {
        if s.menu_open && s.finish_menu {
            s.finish_menu = false;
        } else {
            s.screen_open = false;
            s.menu_open = false;
        }
        return true;
    }
    let Some(source) = key_source(&key.key) else {
        return false;
    };
    if tx.key_repeat() {
        return parts::LETTERS.contains(&source) || matches!(source, "z" | "x");
    }
    match source {
        "z" | "x" => s.shift_octave(source == "x"),
        _ => {
            let Some(i) = parts::LETTERS.iter().position(|k| *k == source) else {
                return false;
            };
            s.press_key(source, parts::FIRST_LETTER_KEY + i as i32);
        }
    }
    true
}
fn key_source(key: &Key) -> Option<&'static str> {
    match key {
        Key::Enter => Some("enter"),
        Key::Text(t) => {
            let t = t.to_lowercase();
            [" ", "z", "x"]
                .into_iter()
                .chain(parts::LETTERS)
                .find(|k| **k == t)
        }
        _ => None,
    }
}
fn key_up(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    key_source(&key.key).is_some_and(|source| s.release_key(source))
}
pub fn run() {
    let spec = AppSpec {
        min_size: Some((900., 600.)),
        setup: Some(|s: &mut State, w| {
            let midi = Midi::start();
            let wake = w.clone();
            midi.on_echo(move || wake());
            s.wake = Some(w);
            s.midi = Some(midi);
        }),
        poll: Some(poll),
        on_key: Some(keys),
        scenes: &[
            ("fixture", |s| {
                s.headless = true;
                if !s.paths.is_empty() {
                    s.start(0);
                }
            }),
            ("calm", |s| {
                s.headless = true;
                s.calm = true;
                if !s.paths.is_empty() {
                    s.start(0);
                }
            }),
            ("empty", |s| {
                s.headless = true;
            }),
            ("white-blue", |s| {
                s.headless = true;
                s.finish = 1;
                if s.paths.len() > 2 {
                    s.start(2);
                }
            }),
            ("parameters", |s| {
                s.headless = true;
                if let Some(i) = (0..s.paths.len().min(40)).find(|&i| {
                    s.start(i);
                    !s.parameters.is_empty()
                }) {
                    s.start(i);
                    s.mode(Mode::Parameters);
                    s.screen_open = true;
                }
            }),
            ("screen", |s| {
                s.headless = true;
                if !s.paths.is_empty() {
                    s.start(0);
                }
                s.screen_open = true;
            }),
            ("menu", |s| {
                s.headless = true;
                if !s.paths.is_empty() {
                    s.start(0);
                }
                s.menu_open = true;
            }),
            ("finishes", |s| {
                s.headless = true;
                if !s.paths.is_empty() {
                    s.start(0);
                }
                s.menu_open = true;
                s.finish_menu = true;
            }),
            ("folded", |s| {
                s.headless = true;
                s.library = false;
                if !s.paths.is_empty() {
                    s.start(0);
                }
            }),
        ],
        ..AppSpec::new("FM-1 Desktop", (1280., 800.), State::new, view)
    };
    App::new(spec)
        .titlebar(rune::Titlebar::new(library::BAND))
        .compositor(gfx::DeskGfx::default())
        .run();
}
