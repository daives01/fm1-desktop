use super::{
    Mode, State,
    finish::c,
    parts::{self, BUTTON_H, LOUD, QUIET, black, body, strong, title, white},
};
use crate::firmware::{self, Event};
use rune::{Align, El, ImageFilter, Key, Phase, col, el, row, text};

const W: f32 = firmware::WIDTH as f32;
const H: f32 = firmware::HEIGHT as f32;
const FRAME: f32 = 10.;
const HEADER_SIDE: f32 = 180.;
const METER: &str = "#7fc8ff";

fn drag_phase(phase: Phase) -> i32 {
    match phase {
        Phase::Down => 0,
        Phase::Move => 1,
        Phase::Up => 2,
    }
}

fn parameters(s: &State) -> El {
    let ink = c(LOUD);
    let dim = c(QUIET);
    let mut list = col().gap(2.).padding(16.).w_full();
    for p in &s.parameters {
        let (i, value, min, max) = (p.index, p.value, p.min, p.max);
        let step = if min.fract() == 0. && max.fract() == 0. && max - min > 4. {
            1.
        } else {
            (max - min) / 100.
        };
        let decimals = match (step, max - min) {
            (1., _) => 0,
            (_, range) if range <= 1. => 2,
            _ => 1,
        };
        let fill = ((value - min) / (max - min).max(f32::EPSILON)).clamp(0., 1.);
        let nudge = |key: String, glyph: &'static str, to: f32| {
            el().key(key)
                .role("button")
                .label(if glyph == "−" {
                    format!("Decrease {}", p.name)
                } else {
                    format!("Increase {}", p.name)
                })
                .focusable(true)
                .size(26., 22.)
                .radius(5.)
                .fill(white(0.05))
                .hover_fill(white(0.12))
                .press_fill(white(0.2))
                .focus_ring(1.5, 1., ink)
                .center()
                .child(text(glyph).font(strong()).color(ink))
                .on_press(move |s: &mut State| s.event(Event(10, i, 0, to, 0)))
        };
        list = list.child(
            row()
                .w_full()
                .h(28.)
                .gap(10.)
                .items_center()
                .child(text(&p.name).font(body()).color(dim).w(200.).truncate())
                .child(
                    el().grow(1.)
                        .h(4.)
                        .radius(2.)
                        .fill(white(0.08))
                        .child(el().w_frac(fill).h_full().radius(2.).fill(c(METER))),
                )
                .child(
                    text(format!("{value:.decimals$}"))
                        .font(strong().features("'tnum' 1"))
                        .color(ink)
                        .align(Align::End)
                        .w(56.),
                )
                .child(nudge(format!("param-{i}-minus"), "−", value - step))
                .child(nudge(format!("param-{i}-plus"), "+", value + step)),
        );
    }
    col()
        .w_full()
        .h_full()
        .scroll(Default::default())
        .child(list)
}

fn surface(s: &State, w: f32, h: f32) -> El {
    let surface = el()
        .size(w, h)
        .key("display-full")
        .fill(c("#05070a"))
        .radius(6.)
        .clip_rounded(6.)
        .center();
    if !s.has_frame {
        let (copy, ink) = parts::screen_message(s);
        return surface.child(text(copy).font(body()).color(ink));
    }
    match s.mode {
        Mode::Display => surface
            .pixels(&s.pixels)
            .image_filter(ImageFilter::Nearest)
            .on_drag(|s: &mut State, d, _| {
                let x = (d.x / d.w * W).clamp(0., W - 1.) as i32;
                let y = (d.y / d.h * H).clamp(0., H - 1.) as i32;
                let phase = drag_phase(d.phase);
                s.event(Event(
                    16,
                    phase,
                    i32::from(phase != 2),
                    (y * 512 + x) as f32,
                    0,
                ));
            }),
        Mode::Stage => {
            let (sw, sh) = s.stage_size.unwrap_or((480, 320));
            let scale = (w / sw as f32).min(h / sh as f32);
            surface.child(
                el().size(sw as f32 * scale, sh as f32 * scale)
                    .pixels(&s.stage_pixels)
                    .on_drag(move |s: &mut State, d, _| {
                        let x = (d.x / scale).clamp(0., (sw - 1) as f32) as i32;
                        let y = (d.y / scale).clamp(0., (sh - 1) as f32) as i32;
                        let phase = drag_phase(d.phase);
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
        Mode::Parameters => surface.child(parameters(s)),
    }
}

fn tab(key: &'static str, name: &'static str, on: bool) -> El {
    el().key(key)
        .role("tab")
        .label(name)
        .checked(on)
        .focusable(true)
        .h(BUTTON_H)
        .px(14.)
        .radius(BUTTON_H / 2.)
        .center()
        .fill(if on { white(0.14) } else { white(0.0) })
        .hover_fill(white(0.08))
        .focus_ring(2., 2., c(LOUD))
        .child(
            text(name)
                .font(strong())
                .color(c(if on { LOUD } else { QUIET })),
        )
}

fn modes(s: &State) -> El {
    let mut tabs = row().gap(4.).items_center();
    let options = [
        ("panel", "Display", Mode::Display, true),
        ("stage", "Stage", Mode::Stage, s.stage_size.is_some()),
        (
            "parameters",
            "Parameters",
            Mode::Parameters,
            !s.parameters.is_empty(),
        ),
    ];
    if !s.has_frame || options.iter().filter(|o| o.3).count() < 2 {
        return tabs;
    }
    for (key, name, mode, offered) in options {
        if offered {
            tabs = tabs
                .child(tab(key, name, s.mode == mode).on_press(move |s: &mut State| s.mode(mode)));
        }
    }
    tabs
}

pub fn screen(s: &State, window: (f32, f32)) -> El {
    let (ww, wh) = window;
    let w = (ww - 120.).min((wh - 150.) * W / H).max(240.);
    let h = w * H / W;
    let done = el()
        .key("screen-close")
        .role("button")
        .label("Close the screen")
        .focusable(true)
        .h(BUTTON_H)
        .px(14.)
        .radius(BUTTON_H / 2.)
        .center()
        .fill(white(0.1))
        .hover_fill(white(0.16))
        .press_fill(white(0.22))
        .focus_ring(2., 2., c(LOUD))
        .on_press(|s: &mut State| s.screen_open = false)
        .child(text("Done").font(strong()).color(c(LOUD)));
    let name = s
        .selected
        .and_then(|i| s.paths.get(i))
        .map_or("", |e| e.name.as_str());
    el().key("screen-view")
        .role("dialog")
        .label("Screen")
        .absolute(0., 0.)
        .size(ww, wh)
        .fill(black(0.78))
        .backdrop_blur(18.)
        .center()
        .on_press(|s: &mut State| s.screen_open = false)
        .on_key(|s: &mut State, k, _| {
            if matches!(k.key, Key::Escape) {
                s.screen_open = false;
                true
            } else {
                false
            }
        })
        .child(
            col()
                .gap(14.)
                .on_press(|_: &mut State| ())
                .child(
                    row()
                        .w(w + 2. * FRAME)
                        .h(30.)
                        .items_center()
                        .child(
                            row()
                                .w(HEADER_SIDE)
                                .child(text(name).font(title()).color(c(LOUD)).truncate()),
                        )
                        .child(row().grow(1.).justify_center().child(modes(s)))
                        .child(row().w(HEADER_SIDE).justify_end().child(done)),
                )
                .child(
                    el().padding(FRAME)
                        .radius(16.)
                        .fill(c("#0a0b0d"))
                        .border_gradient(1., white(0.18), white(0.03))
                        .child(surface(s, w, h)),
                ),
        )
}
