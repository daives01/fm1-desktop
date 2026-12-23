use super::{
    State,
    finish::c,
    library::BAND,
    parts::{BUTTON_H, FAULT, LOUD, QUIET, RADIUS, body, caption, white},
};
#[cfg(not(target_arch = "wasm32"))]
use rune::FileDialogOptions;
const CLUSTER_W: f32 = 440.;
const DOT: f32 = 10.;
use rune::{El, TextStyle, el, row, text};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;
#[derive(Default)]
pub struct Record {
    #[cfg(not(target_arch = "wasm32"))]
    pub folder: PathBuf,
    pub float: bool,
    pub wait: bool,
    pub running: bool,
    pub active: bool,
    pub ms: u64,
    pub saved: PathBuf,
}
#[cfg(not(target_arch = "wasm32"))]
impl State {
    fn set_record_folder(&mut self, path: PathBuf) {
        self.record.folder = path;
        self.save_prefs()
    }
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

fn dot(on: bool) -> El {
    let dot = el().size(DOT, DOT).radius(DOT / 2.);
    if on {
        dot.fill(c(FAULT))
    } else {
        dot.border(1.5, c(FAULT))
    }
}

fn button(s: &State) -> El {
    let ready = s.record.running;
    let live = s.record.active;
    let label = if live {
        clock(s.record.ms)
    } else {
        "Record".to_string()
    };
    let mut ink = TextStyle::new(13., 550.);
    if live {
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
        .child(dot(live))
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
    if let Some(error) = &s.player.save_error {
        line = line.child(note(error.clone(), true))
    } else if !s.record.saved.as_os_str().is_empty() {
        line = line.child(reveal(s.record.saved.clone()))
    }
    if cfg!(target_arch = "wasm32") {
        line
    } else {
        line.child(button(s))
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub fn pick_folder(tx: &mut rune::Tx, current: &Path) {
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
