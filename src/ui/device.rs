use super::{
    Grab, State,
    controls::{BLOCK, Button},
    finish::{Finish, c, is_light},
    gfx::{self, LABELS, PRINT},
    library,
    parts::{self, LOUD, black, in_trouble, legend, print_style},
    scene::{self, Desk, mm},
};
use crate::firmware;
use rune::{Cursor, El, ImageFilter, PayloadDragOutcome, TextStyle, el, text};

fn on_plate(desk: &Desk, x: f32, y: f32, w: f32, h: f32, child: El) -> El {
    let [px, py] = desk.plate(x, y);
    el().absolute(px - w / 2., py - h / 2.)
        .size(w, h)
        .center()
        .child(child)
}

fn at_rect(r: [f32; 4], child: El) -> El {
    el().absolute(r[0], r[1]).size(r[2], r[3]).child(child)
}

pub fn print(s: &State, f: &Finish, desk: &Desk, window: (f32, f32)) -> El {
    let p = desk.ppm;
    let silk = |t: &str| text(t).font(print_style(mm(13.) * p)).color(c(f.print));
    let mut layer = el()
        .key("print")
        .mark(PRINT)
        .absolute(0., 0.)
        .size(window.0, window.1);
    for &(x, _, label_y, name, _) in &scene::KNOBS {
        layer = layer.child(on_plate(
            desk,
            mm(x),
            mm(label_y),
            mm(150.) * p,
            mm(20.) * p,
            silk(name),
        ));
    }
    let wordmark = text("M-VAVE")
        .font(TextStyle::new(mm(19.) * p, 500.).tracking(mm(2.) * p))
        .color(c(f.print));
    layer = layer.child(on_plate(
        desk,
        mm(scene::WORDMARK[0]),
        mm(scene::WORDMARK[1]),
        mm(200.) * p,
        mm(26.) * p,
        wordmark,
    ));
    let ink = black(if is_light(c(f.rubber)) { 0.5 } else { 0.75 });
    let dot = mm(5.) * p;
    for [x, y] in scene::SEAMS {
        layer = layer.child(on_plate(
            desk,
            mm(x),
            mm(y),
            dot,
            dot,
            el().size(dot, dot).radius(dot / 2.).fill(ink),
        ));
    }
    for (r, line) in BLOCK.iter().enumerate() {
        for (i, &b) in line.iter().enumerate() {
            let [x, y] = scene::block_button(r, i);
            layer = layer.child(on_plate(
                desk,
                mm(x),
                mm(y),
                mm(47.) * p,
                mm(45.) * p,
                legend(b.legend(), f, mm(9.5) * p),
            ));
        }
    }
    for (k, b) in [Button::OctDown, Button::OctUp].into_iter().enumerate() {
        let [x, y] = scene::OCT_CENTRES[k];
        layer = layer.child(on_plate(
            desk,
            mm(x),
            mm(y),
            mm(64.) * p,
            mm(34.) * p,
            legend(b.legend(), f, mm(9.) * p),
        ));
    }
    for k in 0..27 {
        if let Some(name) = scene::sharp_name(k) {
            let [x, y] = scene::key_centre(k);
            layer = layer.child(on_plate(
                desk,
                mm(x),
                mm(y + 22.),
                mm(44.) * p,
                mm(20.) * p,
                legend(name, f, mm(8.4) * p),
            ));
        }
    }
    let [bx, by, ..] = scene::BEZEL;
    let [px, py, side] = scene::PANEL;
    let panel = mm(side) * p;
    let height = if s.player.has_device {
        panel
    } else {
        panel * firmware::HEIGHT as f32 / firmware::WIDTH as f32
    };
    let frame = el()
        .key("display")
        .role("img")
        .label("FM-1 screen")
        .size(panel, height)
        .center();
    let frame = if s.player.has_frame {
        let frame = if s.player.has_device {
            frame
                .pixels(&s.player.device_pixels)
                .image_filter(ImageFilter::Nearest)
        } else {
            frame.pixels(&s.player.pixels)
        };
        if in_trouble(s) {
            frame.child(
                el().absolute(0., panel * 0.56)
                    .w(panel)
                    .padding(panel * 0.03)
                    .fill(black(0.8))
                    .child(screen_text(
                        &s.player.status.text,
                        panel,
                        c(parts::SCREEN_FAULT),
                    )),
            )
        } else {
            frame
        }
    } else {
        let (copy, ink) = parts::screen_message(s);
        frame
            .padding(panel * 0.06)
            .child(screen_text(&copy, panel, ink))
    };
    layer.child(on_plate(
        desk,
        mm(bx + px + side / 2.),
        mm(by + py + side / 2.),
        panel,
        panel,
        frame,
    ))
}

fn screen_text(copy: &str, panel: f32, ink: rune::Color) -> El {
    text(copy)
        .font(TextStyle::new(panel * 0.055, 550.))
        .color(ink)
        .wrap()
        .max_w(panel * 0.88)
}

pub fn controls(s: &State, desk: &Desk) -> Vec<El> {
    let mut out = Vec::new();
    let d = scene::knob_d();
    for &(x, y, _, name, id) in &scene::KNOBS {
        let r = desk.face(mm(x), mm(y), d, d, scene::KNOB_H);
        out.push(at_rect(
            r,
            match id {
                Some(id) => parts::encoder(id, name, r[2]),
                None => parts::master(r[2], s),
            },
        ));
    }
    for (r, line) in BLOCK.iter().enumerate() {
        for (i, &b) in line.iter().enumerate() {
            let [x, y] = scene::block_button(r, i);
            let rect = desk.face(mm(x), mm(y), mm(47.), mm(45.), scene::BUTTON_H);
            out.push(at_rect(
                rect,
                parts::button(b, s.panel.profile, rect[2], rect[3]),
            ));
        }
    }
    for (k, b) in [Button::OctDown, Button::OctUp].into_iter().enumerate() {
        let [x, y] = scene::OCT_CENTRES[k];
        let rect = desk.face(mm(x), mm(y), mm(64.), mm(34.), scene::BUTTON_H);
        out.push(at_rect(
            rect,
            parts::button(b, s.panel.profile, rect[2], rect[3]),
        ));
    }
    for k in 0..27 {
        let [x, y] = scene::key_centre(k);
        let size = if scene::is_sharp(k) {
            scene::SHARP_PX
        } else {
            scene::NATURAL_PX
        };
        let rect = desk.face(mm(x), mm(y), mm(size[0]), mm(size[1]), scene::KEY_H);
        out.push(at_rect(rect, parts::key(k, s, rect[2], rect[3])));
    }
    let [bx, by, ..] = scene::BEZEL;
    let [px, py, side] = scene::PANEL;
    let rect = desk.face(
        mm(bx + px + side / 2.),
        mm(by + py + side / 2.),
        mm(side),
        mm(side),
        scene::BEZEL_TOP,
    );
    out.push(at_rect(
        rect,
        el().key("screen")
            .role("button")
            .label("Open the screen full size")
            .help("Open the screen")
            .focusable(true)
            .size(rect[2], rect[3])
            .radius(4.)
            .focus_ring(2., 2., c(LOUD))
            .cursor(Cursor::ZoomIn)
            .on_press(|s: &mut State| s.overlay.screen = true),
    ));
    out.extend(cartridge(s, desk));
    out
}

fn cartridge(s: &State, desk: &Desk) -> Vec<El> {
    let Some(i) = s.library.selected.filter(|&i| i < s.library.entries.len()) else {
        return Vec::new();
    };
    let name = s.library.entries[i].name.clone();
    let out_len = scene::CART_L - scene::CART_IN;
    let r = desk.face(
        scene::slot_x(),
        -out_len / 2.,
        scene::CART_W,
        out_len,
        scene::CART_TOP,
    );
    let handle = el()
        .key("stop-session")
        .role("button")
        .label(format!("Eject {name}"))
        .help("Click or drag out to eject")
        .focusable(true)
        .size(r[2], r[3])
        .radius(6.)
        .focus_ring(2., 2., c(LOUD))
        .cursor(Cursor::Grab)
        .on_press(|s: &mut State| s.eject())
        .drag_payload(Grab::Seated(i))
        .drag_preview_opacity(0.)
        .on_payload_drag_start(move |s: &mut State, _, _| s.library.grab = Some(Grab::Seated(i)))
        .on_payload_drag_end(|s: &mut State, outcome, _| {
            if outcome != PayloadDragOutcome::Dropped
                && matches!(s.library.grab, Some(Grab::Seated(_)))
            {
                s.eject();
            }
            s.end_grab();
        });
    vec![at_rect(r, handle)]
}

pub fn labels(s: &State) -> El {
    let mut layer = el().key("labels").mark(LABELS).absolute(0., 0.);
    let grab = s.library.grab.map(|g| g.index());
    for (j, index) in [s.library.selected, grab, s.library.last_out]
        .into_iter()
        .enumerate()
    {
        let Some(entry) = index.and_then(|i| s.library.entries.get(i)) else {
            continue;
        };
        let r = gfx::label_rect(j);
        layer = layer.child(at_rect(r, library::label(&entry.name, r[2], r[3])));
    }
    layer
}
