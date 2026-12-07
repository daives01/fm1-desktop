#[cfg(not(target_arch = "wasm32"))]
use super::record::{pick_folder, tilde};
use super::{
    Menu, State,
    finish::{FINISHES, c},
    icons,
    library::icon_button,
    parts::{LOUD, MENU_PADDING, PANEL, QUIET, RADIUS, black, body, caption, strong, white},
};
use rune::{El, Key, Shadow, Spring, TextStyle, col, el, row, text};
use std::f32::consts::PI;

const MENU_W: f32 = 248.;
const SOURCE: &str = "https://github.com/daives01/fm1-desktop";
#[cfg(target_arch = "wasm32")]
const RELEASES: &str = "https://github.com/daives01/fm1-desktop/releases/latest";
const SUPPORT: &str = "https://buymeacoffee.com/danielives";
const SWATCH: f32 = 14.;

fn dots() -> El {
    let dot = || el().size(3.5, 3.5).radius(1.75).fill(c(QUIET));
    row().gap(3.).child(dot()).child(dot()).child(dot())
}

pub fn menu_button(s: &State) -> El {
    icon_button("menu", "Finish and options", dots())
        .checked(s.overlay.menu.is_some())
        .fill(if s.overlay.menu.is_some() {
            white(0.1)
        } else {
            white(0.)
        })
        .on_press(|s: &mut State| {
            s.overlay.menu = s.overlay.menu.is_none().then_some(Menu::Options);
        })
}

fn swatch(i: usize, size: f32) -> El {
    let f = &FINISHES[i];
    el().size(size, size)
        .radius(size / 2.)
        .linear_gradient(
            PI * 0.75,
            [
                (0., c(f.body)),
                (0.5, c(f.body)),
                (0.5, c(f.rubber)),
                (1., c(f.rubber)),
            ],
        )
        .border(1., white(0.16))
}

fn item(key: String, role: &'static str, label: &str, on: bool) -> El {
    row()
        .key(key)
        .role(role)
        .label(label.to_string())
        .checked(on)
        .focusable(true)
        .w_full()
        .h(30.)
        .px(10.)
        .gap(10.)
        .radius(RADIUS)
        .items_center()
        .hover_fill(white(0.06))
        .press_fill(white(0.1))
        .focus_ring(2., -1., c(LOUD))
}

fn check(on: bool) -> El {
    text(if on { "✓" } else { "" })
        .font(strong())
        .color(c(LOUD))
        .w(12.)
}

fn switch(on: bool) -> El {
    el().size(28., 16.)
        .radius(8.)
        .fill(if on { c(LOUD) } else { white(0.12) })
        .child(
            el().absolute(if on { 14. } else { 2. }, 2.)
                .size(12., 12.)
                .radius(6.)
                .fill(if on { c(PANEL) } else { c(LOUD) }),
        )
}

fn label(s: &str) -> El {
    text(s).font(body()).color(c(LOUD))
}

fn chevron(glyph: &'static str) -> El {
    text(glyph).font(TextStyle::new(15., 500.)).color(c(QUIET))
}

fn finishes(s: &State) -> El {
    let back = item("finish-back".into(), "menuitem", "Back", false)
        .on_press(|s: &mut State| s.overlay.menu = Some(Menu::Options))
        .child(chevron("‹").w(SWATCH))
        .child(text("Finish").font(strong()).color(c(LOUD)).grow(1.));
    let mut list = col()
        .w_full()
        .gap(1.)
        .child(back)
        .child(el().w_full().h(1.).my(4.).fill(white(0.06)));
    for (i, f) in FINISHES.iter().enumerate() {
        let on = s.look.finish == i;
        list = list.child(
            item(format!("finish-{i}"), "menuitemradio", f.name, on)
                .on_press(move |s: &mut State| {
                    s.look.finish = i;
                    s.save_prefs();
                })
                .child(swatch(i, SWATCH))
                .child(label(f.name).grow(1.))
                .child(check(on)),
        );
    }
    list
}

fn options(s: &State) -> El {
    let current = &FINISHES[s.look.finish];
    let finish = item(
        "finish".into(),
        "menuitem",
        &format!("Finish: {}", current.name),
        false,
    )
    .on_press(|s: &mut State| s.overlay.menu = Some(Menu::Finishes))
    .child(label("Finish").grow(1.))
    .child(swatch(s.look.finish, SWATCH))
    .child(text(current.name).font(body()).color(c(QUIET)))
    .child(chevron("›"));
    let link = s.link.mirror.then(|| link_state(&s.link.status));
    let mirror = item(
        "mirror".into(),
        "switch",
        "Mirror to an FM-1 running Link",
        s.link.mirror,
    )
    .help("Show the screen on an FM-1 connected over USB and running Link")
    .on_press(|s: &mut State| s.toggle_mirror())
    .h(if link.is_some() { 44. } else { 30. })
    .child(
        col()
            .grow(1.)
            .gap(2.)
            .child(label("Mirror to FM-1 (Link)"))
            .children(link.map(|state| {
                text(state)
                    .key("link-state")
                    .font(caption())
                    .color(c(QUIET))
            })),
    )
    .child(switch(s.link.mirror));
    let calm = item(
        "reduce-motion".into(),
        "switch",
        "Reduce motion",
        s.look.calm,
    )
    .on_press(|s: &mut State| {
        s.look.calm = !s.look.calm;
        s.save_prefs();
    })
    .child(label("Reduce motion").grow(1.))
    .child(switch(s.look.calm));
    let dev_on = s.dev.diag.on();
    let dev = item("developer".into(), "switch", "Developer mode", dev_on)
        .help("Record an event stream for debugging and show a diagnostics panel")
        .on_press(|s: &mut State| s.toggle_dev())
        .child(label("Developer mode").grow(1.))
        .child(switch(dev_on));
    col()
        .w_full()
        .gap(1.)
        .child(finish)
        .child(el().w_full().h(1.).my(4.).fill(white(0.06)))
        .child(mirror)
        .child(calm)
        .child(dev)
        .child(el().w_full().h(1.).my(4.).fill(white(0.06)))
        .child(
            text("Recording")
                .font(caption())
                .color(c(QUIET))
                .px(10.)
                .py(3.),
        )
        .children(recording(s))
        .child(el().w_full().h(1.).my(4.).fill(white(0.06)))
        .children(links())
}

fn link(key: &str, url: &'static str, title: &str) -> El {
    item(key.into(), "link", title, false)
        .href(url)
        .help(url)
        .child(label(title).grow(1.))
        .child(rune::icon(&icons::LINK, 10.).color(c(QUIET)))
}

fn links() -> impl Iterator<Item = El> {
    #[cfg(target_arch = "wasm32")]
    let app = Some(link("get-mac-app", RELEASES, "Get the Mac app"));
    #[cfg(not(target_arch = "wasm32"))]
    let app = None;
    app.into_iter().chain([
        link("source", SOURCE, "Source code"),
        link("support", SUPPORT, "Buy me a coffee"),
    ])
}

fn recording(s: &State) -> Vec<El> {
    #[cfg(not(target_arch = "wasm32"))]
    let folder = item(
        "record-folder".into(),
        "menuitem",
        "Save recordings to",
        false,
    )
    .help("Choose where recordings are saved")
    .h(44.)
    .on_press_tx(|s: &mut State, tx| pick_folder(tx, &s.record.folder))
    .child(
        col().grow(1.).gap(2.).child(label("Save to")).child(
            text(tilde(&s.record.folder))
                .key("record-folder-path")
                .font(caption())
                .color(c(QUIET))
                .truncate(),
        ),
    )
    .child(chevron("›"));
    let format = item(
        "record-format".into(),
        "menuitem",
        "Recording format",
        false,
    )
    .help("Switch between 24-bit and 32-bit float WAV")
    .on_press(|s: &mut State| {
        s.record.float = !s.record.float;
        s.save_prefs();
    })
    .child(label("Format").grow(1.))
    .child(
        text(if s.record.float {
            "WAV 32-bit float"
        } else {
            "WAV 24-bit"
        })
        .font(body())
        .color(c(QUIET)),
    );
    let wait = item(
        "record-wait".into(),
        "switch",
        "Start on first sound",
        s.record.wait,
    )
    .help("Begin the file at the first sound after pressing Record")
    .on_press(|s: &mut State| {
        s.record.wait = !s.record.wait;
        s.save_prefs();
    })
    .child(label("Start on first sound").grow(1.))
    .child(switch(s.record.wait));
    #[cfg(not(target_arch = "wasm32"))]
    return vec![folder, format, wait];
    #[cfg(target_arch = "wasm32")]
    vec![format, wait]
}

fn link_state(status: &crate::midi::Status) -> String {
    use crate::link::Protocol;
    match (&status.link, status.protocol) {
        (None, _) => "Looking for an FM-1 running Link".into(),
        (Some(_), Some(Protocol::Stock)) => "Stock Link · update Link for full speed".into(),
        (Some(_), Some(Protocol::Frames)) => status.stats.last_latency.map_or_else(
            || "Connected".into(),
            |latency| {
                format!(
                    "Connected · {:.0} ms to screen",
                    latency.as_secs_f64() * 1000.
                )
            },
        ),
        (Some(_), _) => "Connecting…".into(),
    }
}

pub fn menu(s: &State, at: [f32; 2], window: (f32, f32)) -> El {
    let panel = col()
        .key("menu-panel")
        .role("menu")
        .label("Finish and options")
        .instant_changes()
        .motion(Spring::NONE)
        .absolute(at[0] - MENU_W, at[1])
        .w(MENU_W)
        .padding(MENU_PADDING)
        .radius(RADIUS + MENU_PADDING)
        .fill(c(PANEL))
        .border(1., white(0.08))
        .box_shadow(Shadow {
            y: 12.,
            blur: 32.,
            color: black(0.55),
            ..Shadow::default()
        })
        .on_press(|_: &mut State| ())
        .child(if s.overlay.menu == Some(Menu::Finishes) {
            finishes(s)
        } else {
            options(s)
        });
    el().key("menu-scrim")
        .absolute(0., 0.)
        .size(window.0, window.1)
        .on_press(|s: &mut State| s.overlay.menu = None)
        .on_key(|s: &mut State, k, _| {
            if !matches!(k.key, Key::Escape) {
                return false;
            }
            s.overlay.back();
            true
        })
        .child(panel)
}

pub fn status(s: &State) -> El {
    el().key("status")
        .role("status")
        .label(s.player.status.text.clone())
        .absolute(0., 0.)
        .size(1., 1.)
        .opacity(0.)
        .child(text(&s.player.status.text).font(TextStyle::new(1., 400.)))
}

pub fn corner(s: &State, corner: [f32; 2]) -> Option<El> {
    #[cfg(target_arch = "wasm32")]
    let (key, url, label) = {
        let _ = s;
        (
            "get-mac-app-corner",
            RELEASES.to_string(),
            "Get the Mac app".to_string(),
        )
    };
    #[cfg(not(target_arch = "wasm32"))]
    let (key, url, label) = {
        let release = s.update.lock().unwrap().clone()?;
        (
            "update-link",
            release.url,
            format!("v{} available", release.version),
        )
    };
    Some(
        row()
            .key(key)
            .href(url)
            .label(label.clone())
            .absolute(corner[0] - 144., corner[1] - 26.)
            .w(130.)
            .h(20.)
            .justify_end()
            .items_center()
            .child(text(label).font(caption()).color(c(QUIET))),
    )
}
