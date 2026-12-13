use super::{
    State,
    finish::c,
    library::BAND,
    parts::{BUTTON_H, FAULT, LOUD, QUIET, RADIUS, body, caption, white},
};
use crate::{
    paths,
    session::{Command, Format, Note, Request},
};
#[cfg(not(target_arch = "wasm32"))]
use rune::FileDialogOptions;
use rune::{El, TextStyle, Tx, el, prefs::Prefs, row, text};
#[cfg(not(target_arch = "wasm32"))]
use std::process;
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering::Relaxed,
};

const PREF_FOLDER: &str = "recordFolder";
const PREF_FLOAT: &str = "recordFloat";
const PREF_WAIT: &str = "recordWaitForSound";
const CLUSTER_W: f32 = 440.;
const DOT: f32 = 10.;

#[derive(Clone, Debug, PartialEq)]
pub enum Take {
    Idle,
    Armed,
    On,
    Finishing,
    Saved { path: PathBuf, full: bool },
    Failed(String),
}

pub struct Record {
    pub folder: PathBuf,
    pub float: bool,
    pub wait: bool,
    pub take: Take,
    shown_ms: u64,
}

impl Record {
    pub fn load(prefs: &Prefs) -> Self {
        Self {
            folder: prefs
                .get::<String>(PREF_FOLDER)
                .map_or_else(paths::downloads, PathBuf::from),
            float: prefs.get::<bool>(PREF_FLOAT).unwrap_or(false),
            wait: prefs.get::<bool>(PREF_WAIT).unwrap_or(true),
            take: Take::Idle,
            shown_ms: 0,
        }
    }

    pub fn save(&self, mut set: impl FnMut(&str, serde_json::Value)) {
        set(PREF_FOLDER, self.folder.to_string_lossy().as_ref().into());
        set(PREF_FLOAT, self.float.into());
        set(PREF_WAIT, self.wait.into());
    }

    fn format(&self) -> Format {
        if self.float {
            Format::Float32
        } else {
            Format::Pcm24
        }
    }

    fn live(&self) -> bool {
        matches!(self.take, Take::Armed | Take::On)
    }
}

fn file_stem(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|ch| {
            if ch.is_control() || matches!(ch, '/' | '\\' | ':') {
                '-'
            } else {
                ch
            }
        })
        .collect();
    let clean = clean.trim_matches(|ch: char| ch == '.' || ch.is_whitespace());
    if clean.is_empty() {
        "FM-1".into()
    } else {
        clean.chars().take(80).collect()
    }
}

#[cfg(target_arch = "wasm32")]
fn stamp() -> String {
    crate::web::stamp()
}

#[cfg(not(target_arch = "wasm32"))]
fn stamp() -> String {
    process::Command::new("date")
        .arg("+%Y-%m-%d %H%M%S")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| {
            web_time::UNIX_EPOCH
                .elapsed()
                .map_or(0, |d| d.as_secs())
                .to_string()
        })
}

fn unused(folder: &Path, stem: &str) -> PathBuf {
    let mut path = folder.join(format!("{stem}.wav"));
    let mut n = 1;
    while crate::fs::metadata(&path).is_ok() {
        n += 1;
        path = folder.join(format!("{stem} ({n}).wav"));
    }
    path
}

#[cfg(not(target_arch = "wasm32"))]
pub fn tilde(path: &Path) -> String {
    let text = path.to_string_lossy();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() => text
            .strip_prefix(&home)
            .map_or_else(|| text.to_string(), |rest| format!("~{rest}")),
        _ => text.to_string(),
    }
}

fn clock(ms: u64) -> String {
    let secs = ms / 1000;
    match secs / 3600 {
        0 => format!("{}:{:02}", secs / 60, secs % 60),
        h => format!("{h}:{:02}:{:02}", secs / 60 % 60, secs % 60),
    }
}

impl State {
    pub fn toggle_record(&mut self) {
        let Some(session) = &self.player.session else {
            return;
        };
        if self.record.take == Take::Finishing {
            return;
        }
        if self.record.live() {
            session.record(Command::Stop);
            self.halt_record();
            return;
        }
        let name = self
            .library
            .selected
            .and_then(|i| self.library.entries.get(i))
            .map_or("FM-1", |entry| entry.name.as_str());
        let stem = format!("{} {}", file_stem(name), stamp());
        if session.record(Command::Start(Request {
            path: unused(&self.record.folder, &stem),
            format: self.record.format(),
            wait: self.record.wait,
        })) {
            self.record.take = Take::Armed;
        }
    }

    pub fn halt_record(&mut self) {
        if self.record.live() {
            self.record.take = Take::Finishing;
        }
    }

    pub fn settle_record(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(session) = self
            .player
            .session
            .as_ref()
            .or(self.player.retiring.as_ref())
        else {
            return false;
        };
        let reports = session.reports();
        let mut changed = reports.save_error.is_some() || !reports.recording.is_empty();
        if reports.save_error.is_some() {
            self.player.save_error = reports.save_error;
        }
        for note in reports.recording {
            #[cfg(target_arch = "wasm32")]
            if let Note::Saved { path, .. } = &note
                && let Err(e) = download(path)
            {
                self.record.take = Take::Failed(format!("{e:#}"));
                continue;
            }
            match (note, &self.record.take) {
                (Note::Started { .. }, Take::Armed) => self.record.take = Take::On,
                (Note::Saved { path, full, .. }, _) => {
                    self.record.take = Take::Saved { path, full }
                }
                (Note::Cancelled, _) => self.record.take = Take::Idle,
                (Note::Failed(message), _) => self.record.take = Take::Failed(message),
                _ => (),
            }
        }
        if self.record.live() {
            tx.wake_at(now + 0.25);
            let ms = self.recorded_ms();
            changed |= ms != self.record.shown_ms;
            self.record.shown_ms = ms;
        }
        changed
    }

    fn recorded_ms(&self) -> u64 {
        self.player
            .session
            .as_ref()
            .map_or(0, |session| session.meters().recorded_ms.load(Relaxed))
    }

    pub fn set_record_folder(&mut self, folder: PathBuf) {
        self.record.folder = folder;
        self.save_prefs();
    }
}

fn dot(on: bool) -> El {
    let dot = el().size(DOT, DOT).radius(DOT / 2.);
    if on {
        dot.fill(c(FAULT))
    } else {
        dot.border(1.5, c(FAULT))
    }
}

fn button(s: &State) -> El {
    let ready = s.player.session.is_some() && s.record.take != Take::Finishing;
    let live = s.record.live();
    let label = match &s.record.take {
        Take::Armed => "Waiting for sound".to_string(),
        Take::On => clock(s.recorded_ms()),
        Take::Finishing => "Finishing…".to_string(),
        _ => "Record".to_string(),
    };
    let mut ink = TextStyle::new(13., 550.);
    if matches!(s.record.take, Take::On) {
        ink = ink.mono();
    }
    row()
        .key("record")
        .role("button")
        .label(if live { "Stop recording" } else { "Record" })
        .help(if live {
            "Stop recording (⌘R)"
        } else {
            "Record the firmware's audio to a WAV file (⌘R)"
        })
        .focusable(true)
        .disabled(!ready && !live)
        .opacity(if ready || live { 1. } else { 0.4 })
        .h(BUTTON_H)
        .px(10.)
        .gap(8.)
        .radius(RADIUS)
        .items_center()
        .checked(live)
        .fill(white(if live { 0.1 } else { 0. }))
        .hover_fill(white(0.07))
        .press_fill(white(0.12))
        .focus_ring(2., 2., c(LOUD))
        .on_press(|s: &mut State| s.toggle_record())
        .child(dot(matches!(s.record.take, Take::On)))
        .child(text(label).font(ink).color(c(LOUD)))
}

fn note(content: String, fault: bool) -> El {
    text(content)
        .key("record-note")
        .font(caption())
        .color(if fault { c(FAULT) } else { c(QUIET) })
        .truncate()
}

fn reveal(path: PathBuf) -> El {
    el().key("record-reveal")
        .role("button")
        .label("Show in Finder")
        .help("Show in Finder")
        .focusable(true)
        .h(BUTTON_H)
        .px(8.)
        .radius(RADIUS)
        .center()
        .hover_fill(white(0.07))
        .press_fill(white(0.12))
        .focus_ring(2., 2., c(LOUD))
        .on_press_tx(move |_: &mut State, tx| {
            let _ = tx.reveal_path(&path);
        })
        .child(text("Show").font(body()).color(c(LOUD)))
}

pub fn cluster(s: &State, right: f32) -> El {
    let mut line = row()
        .key("record-cluster")
        .absolute(right - CLUSTER_W, (BAND - BUTTON_H) / 2.)
        .w(CLUSTER_W)
        .h(BUTTON_H)
        .gap(6.)
        .items_center()
        .justify_end();
    match (&s.record.take, &s.player.save_error) {
        (Take::Failed(message), _) => {
            line = line.child(note(format!("Recording failed: {message}"), true));
        }
        (_, Some(message)) => line = line.child(note(message.clone(), true)),
        (Take::Saved { path, full }, _) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let label = if *full {
                "WAV limit reached. Saved"
            } else {
                "Saved"
            };
            line = line.child(note(format!("{label} {name}"), *full));
            if cfg!(not(target_arch = "wasm32")) {
                line = line.child(reveal(path.clone()));
            }
        }
        _ => (),
    }
    line.child(button(s))
}

#[cfg(target_arch = "wasm32")]
fn download(path: &Path) -> anyhow::Result<()> {
    let bytes = crate::fs::read(path)?;
    let _ = crate::fs::remove_file(path);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    crate::web::download(&name, &bytes, "audio/wav")
}

#[cfg(not(target_arch = "wasm32"))]
pub fn pick_folder(tx: &mut Tx, current: &Path) {
    tx.open_folder(
        FileDialogOptions {
            title: "Save recordings to".into(),
            directory: Some(current.to_path_buf()),
            ..Default::default()
        },
        |s: &mut State, result, _| {
            if let Ok(Some(folder)) = result {
                s.set_record_folder(folder);
            }
        },
    );
}
