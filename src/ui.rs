use crate::{
    catalog,
    firmware::{self, Event, Firmware},
    session::Session,
};
use rune::{
    AppSpec, Color, Cx, El, FileDialogOptions, Key, KeyEvent, Phase, Pixels, TextEdit, Tx, Waker,
    col, el, row, text, text_input, tok::type_,
};
use std::{path::PathBuf, sync::atomic::Ordering::Relaxed};

struct State {
    paths: Vec<catalog::Entry>,
    query: TextEdit,
    selected: Option<usize>,
    pixels: Pixels,
    stage_pixels: Pixels,
    stage_size: Option<(u32, u32)>,
    parameters: Vec<firmware::Parameter>,
    mode: Mode,
    has_frame: bool,
    status: String,
    wake: Option<Waker>,
    session: Option<Session>,
    retiring: Option<Session>,
    mirror: bool,
    shift: bool,
    notes: Vec<(f64, i32, i32)>,
    cuts: u64,
    headless: bool,
    fixture: Option<Firmware>,
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Display,
    Stage,
    Parameters,
}

impl State {
    fn new() -> Self {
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
            status: "Ready".into(),
            wake: None,
            session: None,
            retiring: None,
            mirror: false,
            shift: false,
            notes: Vec::new(),
            cuts: 0,
            headless: false,
            fixture: None,
        }
    }
    fn stop(&mut self) {
        if let Some(session) = self.session.take() {
            session.cancel();
            if std::env::var_os("FM1_SESSION_TRACE").is_some() {
                eprintln!("FM-1 session: stop requested");
            }
            self.retiring = Some(session);
        }
        self.notes.clear();
        self.fixture = None;
        self.shift = false;
        self.has_frame = false;
        self.stage_size = None;
        self.stage_pixels = Pixels::new();
        self.parameters.clear();
        self.mode = Mode::Display;
        self.cuts = 0;
        self.status = "Stopped".into();
    }
    fn start(&mut self, i: usize) {
        self.stop();
        self.selected = Some(i);
        let Some(path) = self.paths.get(i).map(|entry| entry.path.clone()) else {
            return;
        };
        self.status = "Starting firmware…".into();
        if self.headless {
            match catalog::bytes(&path)
                .and_then(|bytes| Firmware::boot(&bytes, &PathBuf::new(), 48000))
            {
                Ok(fw) => {
                    self.fixture = Some(fw);
                    self.status = "Firmware loaded".into();
                    if let Err(error) = self.refresh_fixture() {
                        self.status = format!("{error:#}");
                    }
                }
                Err(error) => self.status = format!("{error:#}"),
            }
        } else if let Some(wake) = self.wake.clone() {
            self.session = Some(Session::start(
                path,
                self.mirror,
                self.retiring.take(),
                move || wake(),
            ));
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
                Err(e) => error = Some(format!("{e:#}")),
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
                self.status = format!("{error:#}");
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
}
fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut next = Vec::new();
    for (at, kind, id) in std::mem::take(&mut s.notes) {
        if at <= now {
            s.event(Event(kind, id, 0, 0., 0));
        } else {
            next.push((at, kind, id));
        }
    }
    s.notes = next;
    if let Some(due) = s.notes.iter().map(|e| e.0).min_by(f64::total_cmp) {
        tx.wake_at(due);
    }
    let Some(session) = &s.session else {
        return false;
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
    let mut changed = cuts != s.cuts || s.stage_size != stage_size;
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
fn c(hex: &str) -> Color {
    let channel = |at| {
        let value = f32::from(u8::from_str_radix(&hex[at..at + 2], 16).unwrap()) / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    Color {
        r: channel(1),
        g: channel(3),
        b: channel(5),
        a: 1.,
    }
}
fn button(key: impl Into<String>, name: &str, active: bool) -> El {
    el().key(key.into())
        .role("button")
        .label(name)
        .focusable(true)
        .h(32.)
        .center()
        .px(11.)
        .radius(7.)
        .fill(c(if active { "#b8efcd" } else { "#26333a" }))
        .hover(c(if active { "#c8ffdc" } else { "#34464d" }))
        .child(text(name).font(type_::LABEL).truncate().color(c(if active {
            "#10261e"
        } else {
            "#e5efea"
        })))
}
fn heading(s: &str) -> El {
    text(s).font(type_::LABEL).color(c("#96b4ad"))
}
fn panel_button(name: &str, id: i32) -> El {
    let button = button(format!("panel-{id}"), name, false);
    if matches!(id, 9 | 17 | 24) {
        button
            .on_drag(move |s: &mut State, d, _| match d.phase {
                Phase::Down => s.event(Event(3, id, 1, 0., 0)),
                Phase::Up => s.event(Event(3, id, 0, 0., 0)),
                _ => (),
            })
            .on_key(move |s: &mut State, key, tx| {
                if matches!(key.key, Key::Enter) {
                    s.pulse(3, id, tx);
                    true
                } else {
                    false
                }
            })
    } else {
        button.on_press_tx(move |s: &mut State, tx| s.pulse(3, id, tx))
    }
}
fn note(id: i32) -> El {
    let label = format!(
        "{}{}",
        [
            "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "B♭", "B"
        ][(id % 12) as usize],
        3 + id / 12
    );
    let accent = [1, 3, 6, 8, 10].contains(&(id % 12));
    button(format!("note-{id}"), &label, accent)
        .grow(1.)
        .on_drag(move |s: &mut State, d, _| match d.phase {
            Phase::Down => s.event(Event(2, id, 1, 0.8, 0)),
            Phase::Up => s.event(Event(2, id, 0, 0., 0)),
            _ => (),
        })
        .on_key(move |s: &mut State, k, tx| {
            if matches!(k.key, Key::Enter) {
                s.pulse(2, id, tx);
                true
            } else {
                false
            }
        })
}
fn screen(s: &State) -> El {
    let surface = el()
        .size(480., 320.)
        .key("display")
        .fill(c("#0a1114"))
        .radius(4.)
        .center();
    if !s.has_frame {
        return surface.child(heading("Select firmware to start"));
    }
    match s.mode {
        Mode::Display => surface
            .pixels(&s.pixels)
            .image_filter(rune::ImageFilter::Nearest)
            .on_drag(|s: &mut State, d, _| {
                let x = (d.x / d.w * 480.).clamp(0., 479.) as i32;
                let y = (d.y / d.h * 320.).clamp(0., 319.) as i32;
                let phase = match d.phase {
                    Phase::Down => 0,
                    Phase::Move => 1,
                    Phase::Up => 2,
                };
                s.event(Event(
                    16,
                    phase,
                    i32::from(phase != 2),
                    (y * 512 + x) as f32,
                    0,
                ));
            }),
        Mode::Stage => {
            let (w, h) = s.stage_size.unwrap_or((480, 320));
            let scale = (480. / w as f32).min(320. / h as f32);
            surface.child(
                el().size(w as f32 * scale, h as f32 * scale)
                    .pixels(&s.stage_pixels)
                    .on_drag(move |s: &mut State, d, _| {
                        let x = (d.x / scale).clamp(0., (w - 1) as f32) as i32;
                        let y = (d.y / scale).clamp(0., (h - 1) as f32) as i32;
                        let phase = match d.phase {
                            Phase::Down => 0,
                            Phase::Move => 1,
                            Phase::Up => 2,
                        };
                        s.event(Event(
                            19,
                            phase,
                            i32::from(phase != 2),
                            (y * 4096 + x) as f32,
                            0,
                        ));
                    }),
            )
        }
        Mode::Parameters => {
            let mut list = col().gap(4.).padding(10.).w_full();
            for p in &s.parameters {
                let (i, value, min, max) = (p.index, p.value, p.min, p.max);
                let step = if min.fract() == 0. && max.fract() == 0. && max - min > 4. {
                    1.
                } else {
                    (max - min) / 100.
                };
                list = list.child(
                    row()
                        .w_full()
                        .gap(5.)
                        .child(heading(&p.name).w(220.).truncate())
                        .child(button(format!("param-{i}-minus"), "−", false).on_press(
                            move |s: &mut State| s.event(Event(10, i, 0, value - step, 0)),
                        ))
                        .child(heading(&format!("{value:.3}")).w(80.))
                        .child(button(format!("param-{i}-plus"), "+", false).on_press(
                            move |s: &mut State| s.event(Event(10, i, 0, value + step, 0)),
                        )),
                );
            }
            surface.scroll(Default::default()).child(list)
        }
    }
}
fn modes(s: &State) -> El {
    let mut tabs = row().gap(6.);
    for (key, label, mode) in [
        ("panel", "Display", Mode::Display),
        ("stage", "Stage", Mode::Stage),
        ("parameters", "Parameters", Mode::Parameters),
    ] {
        if (mode == Mode::Display
            || (mode == Mode::Stage && s.stage_size.is_some())
            || (mode == Mode::Parameters && !s.parameters.is_empty()))
            && s.has_frame
        {
            tabs = tabs.child(
                button(key, label, s.mode == mode).on_press(move |s: &mut State| s.mode(mode)),
            );
        }
    }
    tabs
}
fn view(s: &State, _: &mut Cx<State>) -> El {
    let mut list = col().gap(5.).w_full();
    let query = s.query.text.trim().to_lowercase();
    let mut matches = 0;
    for (i, entry) in s
        .paths
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.search.contains(&query))
    {
        matches += 1;
        list = list.child(
            button(format!("firmware-{i}"), &entry.name, s.selected == Some(i))
                .w_full()
                .on_press(move |s: &mut State| s.start(i)),
        );
    }
    if matches == 0 {
        list = list.child(heading(if s.paths.is_empty() {
            "Drop a .wasm here"
        } else {
            "No matching firmware"
        }));
    }
    let search = text_input(&s.query, type_::LABEL.lh(24.))
        .key("firmware-search")
        .label("Search firmware")
        .single_line()
        .color(c("#e5efea"))
        .placeholder("Search firmware", c("#96b4ad"))
        .w_full()
        .px(8.)
        .radius(6.)
        .fill(c("#26333a"))
        .on_edit(|s: &mut State| &mut s.query);
    let library = col()
        .w(200.)
        .gap(12.)
        .padding(14.)
        .radius(10.)
        .fill(c("#172329"))
        .child(heading("Firmware library"))
        .child(search)
        .child(el().h(245.).w_full().scroll(Default::default()).child(list))
        .child(
            button("import", "Import firmware…", false).on_press_tx(|_: &mut State, tx| {
                tx.open_files(
                    FileDialogOptions {
                        title: "Import VIBE firmware".into(),
                        filters: vec![("VIBE firmware".into(), vec!["wasm".into()])],
                        ..Default::default()
                    },
                    |s: &mut State, result, _| match result {
                        Ok(Some(files)) => s.import(files),
                        Ok(None) => (),
                        Err(e) => s.status = e.to_string(),
                    },
                );
            }),
        )
        .child(
            button(
                "mirror",
                if s.mirror {
                    "Link mirror on"
                } else {
                    "Link mirror off"
                },
                s.mirror,
            )
            .on_press(|s: &mut State| {
                s.mirror = !s.mirror;
                if let Some(session) = &s.session {
                    session.mirror_on.store(s.mirror, Relaxed);
                }
            }),
        );
    let screen = screen(s);
    let mut soft = row().gap(5.);
    for (i, name) in ["F1", "F2", "F3", "F4", "F5", "F6", "←", "Menu", "→"]
        .into_iter()
        .enumerate()
    {
        soft = soft.child(panel_button(name, [0, 1, 2, 3, 4, 5, 18, 19, 20][i]).grow(1.));
    }
    let mut pads = row().gap(4.);
    for i in 0..16 {
        pads = pads.child(
            button(format!("pad-{i}"), &(i + 1).to_string(), false)
                .px(4.)
                .grow(1.)
                .on_press_tx(move |s: &mut State, tx| s.pulse(1, i, tx)),
        );
    }
    let mut knobs = row().gap(4.);
    for (id, label) in ["1", "2", "3", "4", "A", "B", "Data"]
        .into_iter()
        .enumerate()
    {
        knobs = knobs.child(
            col().grow(1.).center().gap(3.).child(heading(label)).child(
                row()
                    .gap(2.)
                    .child(
                        button(format!("enc-{id}-minus"), "−", false)
                            .px(6.)
                            .on_press(move |s: &mut State| s.event(Event(4, id as i32, 0, -1., 0))),
                    )
                    .child(
                        button(format!("enc-{id}-plus"), "+", false)
                            .px(6.)
                            .on_press(move |s: &mut State| s.event(Event(4, id as i32, 0, 1., 0))),
                    ),
            ),
        );
    }
    let mut keys = row().gap(4.);
    for i in 0..13 {
        keys = keys.child(note(i));
    }
    let mut upper_keys = row().gap(4.);
    for i in 13..25 {
        upper_keys = upper_keys.child(note(i));
    }
    let mut extra = row()
        .gap(5.)
        .child(button("shift", "Shift", s.shift).on_press(|s: &mut State| {
            s.shift = !s.shift;
            s.event(Event(3, 6, i32::from(s.shift), 0., 0));
        }));
    for (name, id) in [
        ("K1", 10),
        ("K2", 11),
        ("K3", 12),
        ("K4", 13),
        ("K5", 14),
        ("K6", 15),
        ("Return", 16),
        ("Data", 24),
    ] {
        extra = extra.child(panel_button(name, id));
    }
    let mut transport = row().gap(5.);
    for (name, id) in [
        ("Play", 23),
        ("Stop", 22),
        ("Rec", 21),
        ("Home", 17),
        ("Enter", 9),
        ("Oct−", 7),
        ("Oct+", 8),
    ] {
        transport = transport.child(panel_button(name, id));
    }
    col()
        .w_full()
        .h_full()
        .padding(18.)
        .gap(12.)
        .fill(c("#10191d"))
        .child(
            row()
                .w_full()
                .justify_between()
                .child(text("FM-1 Desktop").font(type_::TITLE).color(c("#e7f6ef")))
                .child(modes(s))
                .child(
                    button("stop-session", "Stop firmware", false)
                        .on_press(|s: &mut State| s.stop()),
                ),
        )
        .child(
            row().gap(14.).child(library).child(
                col()
                    .w(480.)
                    .gap(6.)
                    .child(screen)
                    .child(soft)
                    .child(knobs)
                    .child(transport)
                    .child(extra),
            ),
        )
        .child(pads)
        .child(keys)
        .child(upper_keys)
        .child(
            row()
                .gap(12.)
                .justify_between()
                .child(heading(&s.status))
                .child(heading(&format!("Audio underruns  {}", s.cuts))),
        )
        .on_drop_files(|s: &mut State, files, _| s.import(files.to_vec()))
}
fn keys(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if key.mods.cmd || key.mods.ctrl || key.mods.alt {
        return false;
    }
    let Key::Text(ch) = &key.key else {
        return false;
    };
    let Some(i) = [
        "a", "w", "s", "e", "d", "f", "t", "g", "y", "h", "u", "j", "k",
    ]
    .iter()
    .position(|k| *k == ch) else {
        return false;
    };
    s.pulse(2, i as i32, tx);
    true
}
pub fn run() {
    rune::run(AppSpec {
        min_size: Some((770., 730.)),
        setup: Some(|s: &mut State, w| {
            s.wake = Some(w);
        }),
        poll: Some(poll),
        on_key: Some(keys),
        scenes: &[("fixture", |s| {
            s.headless = true;
            if !s.paths.is_empty() {
                s.start(0);
            }
        })],
        ..AppSpec::new("FM-1 Desktop", (780., 752.), State::new, view)
    });
}
