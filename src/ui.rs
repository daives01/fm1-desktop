use crate::{
    catalog,
    firmware::{self, Input},
    midi::Midi,
    paths,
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
    notes: Vec<(f64, controls::Control)>,
    cuts: u64,
    headless: bool,
    angles: [f32; 7],
    wheel: [f32; 7],
    held: Vec<controls::Control>,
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

impl State {
    fn new() -> Self {
        let prefs = Prefs::at(paths::interface());
        Self {
            paths: catalog::list(paths::home()),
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
            angles: [0.; 7],
            wheel: [0.; 7],
            held: Vec::new(),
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
            let mut prefs = Prefs::at(paths::interface());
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
            match Session::inline(&path) {
                Ok(session) => self.session = Some(session),
                Err(error) => self.status = Status::fault(&error),
            }
            self.absorb();
        } else if let (Some(wake), Some(midi)) = (self.wake.clone(), &self.midi) {
            let session = Session::start(
                path,
                self.retiring.take(),
                Box::new(midi.display_sink()),
                wake,
            );
            midi.route(session.controls());
            self.session = Some(session);
        }
    }
    fn mode(&mut self, mode: Mode) {
        if self.mode == mode {
            return;
        }
        if self.mode == Mode::Stage || mode == Mode::Stage {
            self.event(Input::ShowStage(mode == Mode::Stage));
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
            match catalog::import(paths::home(), &file) {
                Ok(path) => last = Some(path),
                Err(e) => error = Some(Status::fault(&e)),
            }
        }
        self.paths = catalog::list(paths::home());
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
    fn absorb(&mut self) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let updates = session.take();
        let cuts = session.meters().underruns.load(Relaxed);
        let mut changed = cuts != self.cuts || self.stage_size != updates.stage_size;
        self.cuts = cuts;
        self.stage_size = updates.stage_size;
        if let (Some((w, h)), Some(rgba)) = (updates.stage_size, updates.stage) {
            self.stage_pixels.set(w, h, rgba);
        }
        if let Some(params) = updates.parameters {
            self.parameters = params;
            changed = true;
        }
        if let Some(status) = updates.status {
            self.status = status;
            changed = true;
        }
        if let Some(pixels) = updates.rgba {
            changed |= !self.has_frame;
            self.set_pixels(pixels);
        }
        changed
    }
    fn event(&mut self, e: Input) {
        if let Some(s) = &mut self.session {
            s.event(e);
        }
        if self.headless {
            self.absorb();
        }
    }
    fn pulse(&mut self, control: controls::Control, tx: &mut Tx) {
        self.event(control.input(true));
        let due = tx.clock() + 0.15;
        self.notes.retain(|&(_, c)| c != control);
        self.notes.push((due, control));
        tx.wake_at(due);
    }
    fn hold(&mut self, control: controls::Control, down: bool) {
        self.event(control.input(down));
        self.held.retain(|&h| h != control);
        if down {
            self.held.push(control);
        }
    }
    fn lit(&self, control: controls::Control) -> bool {
        self.held.contains(&control) || self.notes.iter().any(|&(_, c)| c == control)
    }
    fn turn(&mut self, id: usize, steps: i32) {
        if steps == 0 {
            return;
        }
        self.angles[id] += steps as f32 * std::f32::consts::TAU / 24.;
        self.event(Input::Encoder {
            id: id as i32,
            steps: steps as f32,
        });
    }
    fn toggle_mirror(&mut self) {
        self.mirror = !self.mirror;
        if let Some(midi) = &self.midi {
            midi.mirror(self.mirror);
        }
    }
    fn toggle_shift(&mut self) {
        self.shift = !self.shift;
        self.event(Input::Button {
            id: 6,
            down: self.shift,
        });
    }
}
fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut next = Vec::new();
    let mut released = false;
    for (at, control) in std::mem::take(&mut s.notes) {
        if at <= now {
            s.event(control.input(false));
            released = true;
        } else {
            next.push((at, control));
        }
    }
    s.notes = next;
    if let Some(due) = s.notes.iter().map(|e| e.0).min_by(f64::total_cmp) {
        tx.wake_at(due);
    }
    if let Some(midi) = &s.midi {
        let link = midi.status();
        released |= link != s.link;
        s.link = link;
        if s.menu_open && s.mirror {
            tx.wake_at(now + 0.5);
        }
    }
    s.absorb() || released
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
    root.on_drop_files(|s: &mut State, files, _| s.import(files.to_vec()))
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
    let Key::Text(ch) = &key.key else {
        return false;
    };
    let Some(i) = parts::LETTERS.iter().position(|k| *k == ch) else {
        return false;
    };
    s.tap_key(parts::FIRST_LETTER_KEY + i as i32, tx);
    true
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
    s.headless = true;
    if let Some(i) = firmware {
        s.start(i);
    }
}

pub fn run() {
    if std::env::args().any(|arg| arg == "--scene" || arg.starts_with("--scene="))
        && let Err(error) = scene_home()
    {
        eprintln!("Could not prepare the scene library: {error}");
        std::process::exit(1);
    }
    let spec = AppSpec {
        min_size: Some((900., 600.)),
        setup: Some(|s: &mut State, w| {
            s.wake = Some(w);
            s.midi = Some(Midi::start());
        }),
        poll: Some(poll),
        on_key: Some(keys),
        scenes: &[
            ("fixture", |s| scene(s, Some(SYNTH))),
            ("calm", |s| {
                s.calm = true;
                scene(s, Some(SYNTH));
            }),
            ("empty", |s| scene(s, None)),
            ("white-blue", |s| {
                s.finish = 1;
                scene(s, Some(CHECKERBOARD));
            }),
            ("parameters", |s| {
                scene(s, Some(SYNTH));
                s.mode(Mode::Parameters);
                s.screen_open = true;
            }),
            ("stage", |s| {
                scene(s, Some(SYNTH));
                s.mode(Mode::Stage);
                s.screen_open = true;
            }),
            ("screen", |s| {
                scene(s, Some(SYNTH));
                s.screen_open = true;
            }),
            ("menu", |s| {
                scene(s, Some(SYNTH));
                s.menu_open = true;
            }),
            ("finishes", |s| {
                scene(s, Some(SYNTH));
                s.menu_open = true;
                s.finish_menu = true;
            }),
            ("folded", |s| {
                s.library = false;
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
