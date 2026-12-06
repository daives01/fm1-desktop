use super::{
    State,
    finish::c,
    parts::{FAULT, LOUD, PANEL, QUIET, RADIUS, black, strong, white},
};
use crate::{
    diag::{Diag, Target},
    link::Protocol,
    paths, session_log,
};
use rune::{Color, El, Family, Shadow, TextStyle, col, el, row, text};

const W: f32 = 380.;
const PAD: f32 = 10.;
const GAP: f32 = 3.;
const TITLE_H: f32 = 17.;
const LINE_H: f32 = 14.;

pub fn diag() -> Diag {
    let on = std::env::var_os("FM1_DEV").is_some_and(|v| v != "0")
        || std::env::args().any(|arg| arg == "--dev");
    let target = Target::Rotating(paths::home().join("Dev").join("events.ndjson"));
    Diag::new(target.clone(), on)
        .or_else(|error| {
            session_log::write(format_args!("Developer mode unavailable: {error}"));
            Diag::new(target, false)
        })
        .unwrap_or_default()
}

fn elide(path: &str) -> String {
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= 38 {
        return path.into();
    }
    let head: String = chars[..8].iter().collect();
    let tail: String = chars[chars.len() - 29..].iter().collect();
    format!("{head}…{tail}")
}

fn mono() -> TextStyle {
    TextStyle::new(11., 450.).family(Family::Mono)
}

fn line(label: &str, value: String, color: Color) -> El {
    row()
        .w_full()
        .h(LINE_H)
        .gap(8.)
        .child(text(label).font(mono()).color(c(QUIET)).w(44.))
        .child(text(value).font(mono()).color(color).grow(1.).truncate())
}

fn link(s: &State) -> String {
    let status = &s.link.status;
    if !s.link.mirror {
        return "mirror off".into();
    }
    let Some(device) = &status.link else {
        return "searching".into();
    };
    let stats = &status.stats;
    match status.protocol {
        Some(Protocol::Frames) => format!(
            "frames · {} shown · {} resyncs · {}",
            stats.shown_frames,
            stats.resyncs,
            stats.last_latency.map_or("–".into(), |d| format!(
                "{:.0} ms",
                d.as_secs_f64() * 1000.
            ))
        ),
        Some(Protocol::Stock) => format!("stock · {device}"),
        _ => format!("probing · {device}"),
    }
}

pub fn panel(s: &State, left: f32, bottom: f32) -> El {
    let digest = s.dev.diag.digest();
    let path = s
        .dev
        .diag
        .path()
        .map_or_else(String::new, |p| elide(&p.display().to_string()));
    let audio = digest.stats.map_or("waiting for audio".into(), |w| {
        format!(
            "p95 {:.2} ms · max {:.2} · {} underruns · peak {:.2}",
            w.p95_ms, w.max_ms, w.underruns, w.peak
        )
    });
    let draws = digest.stats.map_or("–".into(), |w| {
        let per = |n: u64| n as f64 / w.seconds.max(0.001);
        format!("{:.0}/s · {:.0} changed/s", per(w.draws), per(w.frames))
    });
    let mut list = col()
        .gap(GAP)
        .w_full()
        .child(
            row()
                .w_full()
                .gap(8.)
                .h(TITLE_H)
                .child(text("Developer").font(strong()).color(c(LOUD)))
                .child(text(path).font(mono()).color(c(QUIET)).grow(1.).truncate()),
        )
        .child(line("audio", audio, c(LOUD)))
        .child(line("draw", draws, c(LOUD)))
        .child(line("link", link(s), c(LOUD)));
    if let Some(error) = &digest.error {
        list = list.child(line("error", error.clone(), c(FAULT)));
    }
    for log in &digest.logs {
        list = list.child(line("log", log.clone(), c(LOUD)));
    }
    if digest.logs.is_empty() {
        list = list.child(line("log", "no firmware log yet".into(), c(QUIET)));
    }
    let lines = 3 + usize::from(digest.error.is_some()) + digest.logs.len().max(1);
    let h = 2. * PAD + TITLE_H + lines as f32 * (LINE_H + GAP);
    el().key("dev-panel")
        .role("log")
        .label("Developer mode")
        .absolute(left, bottom - h)
        .size(W, h)
        .padding(PAD)
        .radius(RADIUS)
        .fill(c(PANEL))
        .border(1., white(0.08))
        .box_shadow(Shadow {
            y: 8.,
            blur: 24.,
            color: black(0.45),
            ..Shadow::default()
        })
        .child(list)
}
