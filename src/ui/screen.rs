use super::{
    State,
    finish::c,
    parts::{self, BUTTON_H, LOUD, black, body, strong, title, white},
};
use crate::firmware;
use rune::{El, ImageFilter, Key, col, el, row, text};

const W: f32 = firmware::WIDTH as f32;
const H: f32 = firmware::HEIGHT as f32;
const FRAME: f32 = 10.;
const HEADER_SIDE: f32 = 180.;

fn surface(s: &State, w: f32, h: f32) -> El {
    let surface = el()
        .size(w, h)
        .key("display-full")
        .fill(c("#05070a"))
        .radius(6.)
        .clip_rounded(6.)
        .center();
    if !s.player.has_frame {
        let (copy, ink) = parts::screen_message(s);
        return surface.child(text(copy).font(body()).color(ink));
    }
    surface
        .pixels(&s.player.pixels)
        .image_filter(ImageFilter::Nearest)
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
        .on_press(|s: &mut State| s.overlay.screen = false)
        .child(text("Done").font(strong()).color(c(LOUD)));
    let name = s
        .library
        .selected
        .and_then(|i| s.library.entries.get(i))
        .map_or("", |e| e.name.as_str());
    el().key("screen-view")
        .role("dialog")
        .label("Screen")
        .absolute(0., 0.)
        .size(ww, wh)
        .fill(black(0.78))
        .backdrop_blur(18.)
        .center()
        .on_press(|s: &mut State| s.overlay.screen = false)
        .on_key(|s: &mut State, k, _| {
            if matches!(k.key, Key::Escape) {
                s.overlay.screen = false;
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
                        .child(row().grow(1.))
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
