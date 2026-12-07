use super::{
    State,
    controls::Button,
    finish::{Finish, c, ca},
};
use crate::{firmware::Profile, session::Tone};
use rune::{Color, El, Key, Phase, TextStyle, col, el, text};

pub const LETTERS: [&str; 18] = [
    "a", "w", "s", "e", "d", "f", "t", "g", "y", "h", "u", "j", "k", "o", "l", "p", ";", "'",
];
pub const DIGITS: [(&str, usize); 7] = [
    ("1", 0),
    ("2", 1),
    ("3", 2),
    ("4", 3),
    ("5", 4),
    ("6", 6),
    ("7", 5),
];
pub const FIRST_LETTER_KEY: i32 = 7;

pub const QUIET: &str = "#8f8a86";
pub const LOUD: &str = "#ece7e2";
pub const DESK: &str = "#121114";
pub const PANEL: &str = "#1a191c";
pub const RUNNING: &str = "#5dff8f";
pub const BUSY: &str = "#ffb23f";
pub const FAULT: &str = "#ff4a3a";
pub const SCREEN_HINT: &str = "#5d6a73";
pub const SCREEN_TEXT: &str = "#9fb0bb";
pub const SCREEN_FAULT: &str = "#ff8a7a";

pub const RADIUS: f32 = 8.;
pub const BUTTON_H: f32 = 28.;
pub const MENU_PADDING: f32 = 6.;

pub fn body() -> TextStyle {
    TextStyle::new(13., 450.)
}

pub fn strong() -> TextStyle {
    TextStyle::new(13., 600.)
}

pub fn caption() -> TextStyle {
    TextStyle::new(11., 450.)
}

pub fn title() -> TextStyle {
    TextStyle::new(14., 600.)
}

pub fn white(a: f32) -> Color {
    ca("#ffffff", a)
}
pub fn black(a: f32) -> Color {
    ca("#000000", a)
}

pub fn legend(s: &str, f: &Finish, size: f32) -> El {
    let ink = c(f.legend);
    let t = |s: &str| text(s).font(TextStyle::new(size, 500.).mono()).color(ink);
    match s.split_once('\n') {
        Some((a, b)) => col()
            .items_center()
            .gap(size * 0.12)
            .child(t(a))
            .child(el().w(size * 2.6).h((size * 0.1).max(0.75)).fill(ink))
            .child(t(b)),
        None => t(s),
    }
}

fn target(key: impl Into<String>, role: &'static str, w: f32, h: f32, radius: f32) -> El {
    el().key(key.into())
        .role(role)
        .focusable(true)
        .size(w, h)
        .radius(radius)
        .focus_ring(2., 2., c(LOUD))
}

pub fn button(b: Button, profile: Profile, w: f32, h: f32) -> El {
    let mut el = target(b.key(), "button", w, h, h * 0.24)
        .label(b.legend().replace('\n', " / "))
        .on_drag(move |s: &mut State, d, _| match d.phase {
            Phase::Down => {
                d.data = s.button_down(b).map_or(-1., |id| id as f32);
            }
            Phase::Up => {
                s.button_up((d.data >= 0.).then_some(d.data as i32));
            }
            _ => (),
        })
        .on_key(move |s: &mut State, k, _| {
            if matches!(k.key, Key::Enter) || matches!(&k.key, Key::Text(t) if t == " ") {
                let held = s.button_down(b);
                s.button_up(held);
                true
            } else {
                false
            }
        });
    if !b.help(profile).is_empty() {
        el = el.help(b.help(profile));
    }
    el
}

pub fn encoder_key(id: usize) -> String {
    format!("enc-{id}")
}

fn hint(s: &State, k: &str, size: f32, ink: Color) -> Option<El> {
    s.link.status.link.is_none().then(|| {
        text(k.to_uppercase())
            .font(TextStyle::new(size, 600.).mono())
            .color(ink)
    })
}

pub fn encoder(id: usize, label: &str, d: f32, s: &State) -> El {
    target(encoder_key(id), "slider", d, d, d / 2.)
        .center()
        .children(
            DIGITS
                .iter()
                .find(|&&(_, e)| e == id)
                .and_then(|&(digit, _)| hint(s, digit, d * 0.3, white(0.5))),
        )
        .label(format!("{label} encoder"))
        .on_drag(move |s: &mut State, g, tx| match g.phase {
            Phase::Down => g.data = 0.,
            Phase::Move => {
                let total = (-g.dy / 7.).trunc();
                s.turn(id, (total - g.data) as i32);
                g.data = total;
            }
            Phase::Up => {
                if id == 6 && g.data == 0. && g.dx.abs() < 3. && g.dy.abs() < 3. {
                    s.pulse(super::controls::Control::Button(24), tx);
                }
            }
        })
        .on_wheel(move |s: &mut State, w, _| {
            if w.momentum {
                return true;
            }
            let travel = if w.precise {
                (w.dy / 16.).clamp(-0.34, 0.34)
            } else {
                w.dy.signum()
            };
            s.panel.wheel[id] += travel;
            let steps = s.panel.wheel[id].trunc();
            s.panel.wheel[id] -= steps;
            s.turn(id, steps as i32);
            true
        })
        .on_key(move |s: &mut State, key, tx| match key.key {
            Key::Up | Key::Right => {
                s.turn(id, 1);
                true
            }
            Key::Down | Key::Left => {
                s.turn(id, -1);
                true
            }
            Key::Enter if id == 6 => {
                s.pulse(super::controls::Control::Button(24), tx);
                true
            }
            _ => false,
        })
}

pub fn master(d: f32, s: &State) -> El {
    target("master", "slider", d, d, d / 2.)
        .label("MASTER volume")
        .a11y_value(format!("{}", s.panel.master))
        .on_drag(|s: &mut State, g, _| match g.phase {
            Phase::Down => g.data = f32::from(s.panel.master),
            Phase::Move => s.set_master((g.data - g.dy * 0.8).round() as i32),
            Phase::Up => (),
        })
        .on_wheel(|s: &mut State, w, _| {
            let step = if w.precise {
                w.dy / 4.
            } else {
                w.dy.signum() * 4.
            };
            s.set_master(i32::from(s.panel.master) + step.round() as i32);
            true
        })
        .on_key(|s: &mut State, key, _| match key.key {
            Key::Up | Key::Right => {
                s.set_master(i32::from(s.panel.master) + 4);
                true
            }
            Key::Down | Key::Left => {
                s.set_master(i32::from(s.panel.master) - 4);
                true
            }
            _ => false,
        })
}

pub fn key(k: i32, s: &State, w: f32, h: f32) -> El {
    let letter = usize::try_from(k - FIRST_LETTER_KEY)
        .ok()
        .and_then(|i| LETTERS.get(i));
    target(format!("note-{k}"), "button", w, h, w / 2.)
        .center()
        .children(letter.and_then(|l| {
            let ink = ca(super::finish::FINISHES[s.look.finish].legend, 0.55);
            hint(s, l, w * 0.36, ink)
        }))
        .label(note_name(s.key_pitch(k)))
        .checked(s.key_lit(k))
        .on_drag(move |s: &mut State, d, _| match d.phase {
            Phase::Down => {
                let note = s.key_note(k);
                d.data = note as f32;
                s.key(note, true);
            }
            Phase::Up => s.key(d.data as i32, false),
            _ => (),
        })
        .on_key(
            move |s: &mut State, e, tx| match super::key_source(&e.key) {
                Some(source @ ("enter" | " ")) => {
                    if !tx.key_repeat() {
                        s.press_key(source, k);
                    }
                    true
                }
                _ => false,
            },
        )
}

pub fn note_name(note: i32) -> String {
    let names = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "B♭", "B",
    ];
    format!(
        "{}{}",
        names[note.rem_euclid(12) as usize],
        note.div_euclid(12) - 1
    )
}

pub fn screen_message(s: &State) -> (String, Color) {
    match (s.library.selected, s.player.status.tone) {
        (_, Tone::Fault) => (s.player.status.text.clone(), c(SCREEN_FAULT)),
        (None, _) => ("Insert a cartridge".into(), c(SCREEN_HINT)),
        (Some(_), _) => (s.player.status.text.clone(), c(SCREEN_TEXT)),
    }
}

pub fn in_trouble(s: &State) -> bool {
    s.player.status.tone == Tone::Fault
}
