use super::{
    Grab, State, browse,
    finish::c,
    icons,
    parts::{
        BUSY, BUTTON_H, FAULT, LOUD, PANEL, QUIET, RADIUS, RUNNING, black, body, strong, white,
    },
};
use crate::{
    catalog,
    session::{Status, Tone},
};
use rune::{
    El, FileDialogOptions, Key, LineCap, Shape, Spring, TextEdit, TextStyle, col, el, row, text,
    text_input,
};

pub const WIDTH: f32 = 260.;
pub const BAND: f32 = 48.;
pub const GUTTER: f32 = 12.;
pub const TOGGLE: f32 = 30.;
const ICON_W: f32 = 18.;
pub const INSET: f32 = GUTTER - (TOGGLE - ICON_W) / 2.;
pub const CONTROL_H: f32 = 30.;
const SEARCH: f32 = CONTROL_H + GUTTER - 4.;
const FOOTER: f32 = CONTROL_H + 2. * GUTTER + 1.;
const HALF: f32 = (WIDTH - 2. * GUTTER - 8.) / 2.;

const STRIPES: [&str; 7] = [
    "#e2542b", "#3f7ad6", "#2f9e6e", "#c9a227", "#8a5cd1", "#d0457a", "#4aa3b5",
];

pub fn stripe(name: &str) -> &'static str {
    let hash = name.bytes().fold(2166136261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16777619)
    });
    STRIPES[hash as usize % STRIPES.len()]
}

#[cfg(target_arch = "wasm32")]
pub fn import(tx: &mut rune::Tx) {
    tx.pick_files(
        FileDialogOptions {
            title: "Import firmware".into(),
            filters: vec![("FM-1 firmware".into(), vec!["fwsc".into()])],
            ..Default::default()
        },
        |s: &mut State, result, _| match result {
            Ok(Some(files)) => s.import_handles(files),
            Ok(None) => (),
            Err(e) => s.player.status = Status::new(Tone::Fault, e.to_string()),
        },
    );
}

#[cfg(not(target_arch = "wasm32"))]
pub fn import(tx: &mut rune::Tx) {
    tx.open_files(
        FileDialogOptions {
            title: "Import firmware".into(),
            filters: vec![("FM-1 firmware".into(), vec!["fwsc".into()])],
            ..Default::default()
        },
        |s: &mut State, result, _| match result {
            Ok(Some(files)) => s.import(files),
            Ok(None) => (),
            Err(e) => s.player.status = Status::new(Tone::Fault, e.to_string()),
        },
    );
}

pub fn sidebar_icon(color: rune::Color) -> El {
    let (w, h, line) = (ICON_W, 14., 1.25);
    let pane = 7.;
    let rule = |y: f32| {
        el().absolute(2.5, y)
            .size(pane - 4.5, 1.)
            .radius(0.5)
            .fill(color)
    };
    el().size(w, h)
        .radius(3.5)
        .border(line, color)
        .child(el().absolute(pane, 0.).size(line, h).fill(color))
        .child(rule(3.5))
        .child(rule(6.))
        .child(rule(8.5))
}

pub fn icon_button(key: &'static str, label: &'static str, icon: El) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .size(TOGGLE, BUTTON_H)
        .radius(RADIUS)
        .center()
        .hover_fill(white(0.07))
        .press_fill(white(0.12))
        .focus_ring(2., 2., c(LOUD))
        .child(icon)
}

pub fn toggle(open: bool) -> El {
    icon_button(
        "library-toggle",
        if open { "Hide library" } else { "Show library" },
        sidebar_icon(c(QUIET)),
    )
    .on_press_tx(move |s: &mut State, tx| {
        tx.instant();
        s.set_library(!open);
    })
}

const MINI: f32 = 20.;

fn mini_button(
    key: String,
    label: String,
    shape: Shape,
    press: impl Fn(&mut State) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label.clone())
        .help(label)
        .focusable(true)
        .size(MINI, MINI)
        .radius(5.)
        .hover_fill(white(0.1))
        .press_fill(white(0.16))
        .focus_ring(2., 1., c(LOUD))
        .shape(shape)
        .on_press(press)
}

pub fn star(key: String, name: &str, on: bool, press: impl Fn(&mut State) + 'static) -> El {
    let points: Vec<[f32; 2]> = (0..10)
        .map(|i| {
            let radius = if i % 2 == 0 { 7.5 } else { 3.3 };
            let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.;
            [
                MINI / 2. + radius * angle.cos(),
                MINI / 2. + 0.5 + radius * angle.sin(),
            ]
        })
        .collect();
    let shape = if on {
        Shape::new().fill(points, c(BUSY))
    } else {
        Shape::new().stroke_with(points, true, 1.1, LineCap::Round, c(QUIET))
    };
    let label = if on {
        format!("Unfavorite {name}")
    } else {
        format!("Favorite {name}")
    };
    mini_button(key, label, shape, press)
}

fn cross(key: String, name: &str, press: impl Fn(&mut State) + 'static) -> El {
    let (lo, hi) = (MINI / 2. - 3.5, MINI / 2. + 3.5);
    let shape = Shape::new()
        .line([lo, lo], [hi, hi], 1.4, LineCap::Round, c(QUIET))
        .line([hi, lo], [lo, hi], 1.4, LineCap::Round, c(QUIET));
    mini_button(key, format!("Delete {name}"), shape, press)
}

pub fn hover_row(row: El, key: String) -> El {
    row.on_hover_change(move |s: &mut State, on, _| {
        if on {
            s.library.hover = Some(key.clone());
        } else if s.library.hover.as_deref() == Some(key.as_str()) {
            s.library.hover = None;
        }
    })
}

fn confirm_button(key: String, label: &'static str, name: &str, tone: &str) -> El {
    el().key(key)
        .role("button")
        .label(format!("{label} {name}"))
        .focusable(true)
        .h(22.)
        .px(8.)
        .radius(RADIUS)
        .center()
        .border(1., white(0.14))
        .hover_fill(white(0.06))
        .press_fill(white(0.1))
        .focus_ring(2., 1., c(LOUD))
        .child(text(label).font(strong()).color(c(tone)))
}

fn confirm_row(entry: &catalog::Entry, i: usize) -> El {
    let (gone, kept) = (entry.key.clone(), entry.key.clone());
    row()
        .key(format!("firmware-{i}"))
        .w_full()
        .h(CONTROL_H)
        .px(10.)
        .gap(6.)
        .radius(RADIUS)
        .items_center()
        .fill(white(0.05))
        .child(
            text(format!("Delete {}?", entry.name))
                .font(body())
                .color(c(LOUD))
                .truncate()
                .grow(1.)
                .shrink(),
        )
        .child(
            confirm_button(format!("delete-yes-{i}"), "Delete", &entry.name, FAULT)
                .on_press(move |s: &mut State| s.remove(&gone)),
        )
        .child(
            confirm_button(format!("delete-no-{i}"), "Cancel", &entry.name, LOUD).on_press(
                move |s: &mut State| {
                    if s.library.confirm.as_deref() == Some(kept.as_str()) {
                        s.library.confirm = None;
                    }
                },
            ),
        )
}

fn row_for(s: &State, i: usize) -> El {
    let entry = &s.library.entries[i];
    if s.library.confirm.as_deref() == Some(entry.key.as_str()) {
        return confirm_row(entry, i);
    }
    let hovered = s.library.hover.as_deref() == Some(entry.key.as_str());
    let inserted = s.library.selected == Some(i);
    let lifted = s.library.grab.is_some_and(|g| g.index() == i);
    let mut line = row()
        .key(format!("firmware-{i}"))
        .role("button")
        .label(if inserted {
            format!("{}, in the FM-1. Click to restart.", entry.name)
        } else {
            format!("Insert {}", entry.name)
        })
        .focusable(true)
        .w_full()
        .h(CONTROL_H)
        .px(10.)
        .gap(10.)
        .radius(RADIUS)
        .items_center()
        .fill(if inserted { white(0.07) } else { white(0.) })
        .hover_fill(white(if inserted { 0.09 } else { 0.05 }))
        .press_fill(white(0.11))
        .focus_ring(2., -1., c(LOUD))
        .opacity(if lifted { 0.45 } else { 1. })
        .on_press(move |s: &mut State| s.start(i))
        .drag_payload(Grab::Library(i))
        .drag_preview_opacity(0.)
        .on_payload_drag_start(move |s: &mut State, _, _| s.library.grab = Some(Grab::Library(i)))
        .on_payload_drag_end(|s: &mut State, _, _| s.end_grab())
        .child(el().size(8., 8.).radius(2.).fill(c(stripe(&entry.name))))
        .child(
            text(&entry.name)
                .font(if inserted { strong() } else { body() })
                .color(c(if inserted { LOUD } else { "#cfc9c4" }))
                .truncate()
                .grow(1.)
                .shrink(),
        );
    if entry.update {
        line = line.child(
            el().size(6., 6.)
                .radius(3.)
                .fill(c(BUSY))
                .help("Update available in the Firmware Hub"),
        );
    }
    if inserted {
        line = line.child(
            el().size(6., 6.)
                .radius(3.)
                .fill(c(RUNNING))
                .help("In the FM-1"),
        );
    }
    if hovered || entry.favorite {
        let key = entry.key.clone();
        line = line.child(star(
            format!("star-{i}"),
            &entry.name,
            entry.favorite,
            move |s| s.favorite(&key),
        ));
    }
    if hovered {
        let key = entry.key.clone();
        line = line.child(cross(format!("delete-{i}"), &entry.name, move |s| {
            s.library.confirm = Some(key.clone())
        }));
    }
    hover_row(line, entry.key.clone())
}

fn search_box(
    query: &TextEdit,
    key: &'static str,
    label: &'static str,
    placeholder: String,
    field: fn(&mut State) -> &mut TextEdit,
) -> El {
    text_input(query, body().lh(CONTROL_H - 2.))
        .key(key)
        .label(label)
        .single_line()
        .color(c(LOUD))
        .placeholder(placeholder, c(QUIET))
        .w_full()
        .h(CONTROL_H)
        .px(10.)
        .py(0.)
        .radius(RADIUS)
        .fill(black(0.3))
        .border(1., white(0.06))
        .focus_ring(2., 0., c(LOUD))
        .on_key(move |s: &mut State, k, _| {
            if matches!(k.key, Key::Escape) && !field(s).text.is_empty() {
                *field(s) = Default::default();
                true
            } else {
                false
            }
        })
        .on_edit(field)
}

pub fn footer_button(key: &'static str, label: &'static str, icon: &'static rune::Icon) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(CONTROL_H)
        .px(8.)
        .gap(6.)
        .radius(RADIUS)
        .center()
        .fill(white(0.06))
        .hover_fill(white(0.1))
        .press_fill(white(0.14))
        .focus_ring(2., 2., c(LOUD))
        .child(rune::icon(icon, 14.).color(c(LOUD)))
        .child(text(label).font(strong()).color(c(LOUD)))
}

fn entries(s: &State) -> El {
    let query = s.library.query.text.trim().to_lowercase();
    let mut list = col().w_full().gap(1.).px(GUTTER).py(4.);
    let mut matches = 0;
    for (i, entry) in s.library.entries.iter().enumerate() {
        if entry.name.to_lowercase().contains(&query) {
            matches += 1;
            list = list.child(row_for(s, i));
        }
    }
    if matches == 0 {
        let hint = if s.library.entries.is_empty() {
            "No firmware yet. Get some from the Firmware Hub, import a .fwsc file, or drop one anywhere.".to_string()
        } else {
            format!("Nothing matches “{}”.", s.library.query.text.trim())
        };
        list = list.child(
            text(hint)
                .font(body())
                .color(c(QUIET))
                .wrap()
                .px(10.)
                .py(8.),
        );
    }
    if query.is_empty() {
        list = list.child(get_more());
    }
    list
}

fn hub_button(button: El) -> El {
    #[cfg(target_arch = "wasm32")]
    {
        button.href("https://thefirmwarehub.com")
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        button.on_press(|s: &mut State| s.set_browse(true))
    }
}

fn get_more() -> El {
    hub_button(
        row()
            .key("get-more")
            .role("button")
            .label("Get more firmware from the Firmware Hub")
            .focusable(true)
            .w_full()
            .h(CONTROL_H)
            .px(10.)
            .gap(10.)
            .radius(RADIUS)
            .items_center()
            .hover_fill(white(0.05))
            .press_fill(white(0.11))
            .focus_ring(2., -1., c(LOUD))
            .child(rune::icon(&icons::HUB, 12.).color(c(QUIET)))
            .child(text("Get more firmware…").font(body()).color(c(QUIET))),
    )
}

fn library_footer(s: &State) -> El {
    let updates = s.library.entries.iter().filter(|e| e.update).count();
    row()
        .w_full()
        .gap(8.)
        .child(
            footer_button("import", "Import", &icons::PLUS)
                .w(HALF)
                .help("Import .fwsc files, or drop them anywhere on the window")
                .on_press_tx(|_: &mut State, tx| import(tx)),
        )
        .child(
            hub_button(footer_button("open-hub", "Firmware Hub", &icons::HUB))
                .w(HALF)
                .help(if updates > 0 {
                    "Browse the Firmware Hub. Updates are available."
                } else {
                    "Browse and get firmware from the Firmware Hub"
                })
                .children(
                    (updates > 0)
                        .then(|| el().absolute(6., 6.).size(6., 6.).radius(3.).fill(c(BUSY))),
                ),
        )
}

pub fn library(s: &State, height: f32) -> El {
    let hub = s.browse.open;
    let search = if hub {
        search_box(
            &s.browse.query,
            "hub-search",
            "Search the Firmware Hub",
            format!("Search {} firmware", s.browse.catalog_len()),
            |s| &mut s.browse.query,
        )
    } else {
        search_box(
            &s.library.query,
            "firmware-search",
            "Search firmware",
            format!("Search {} cartridges", s.library.entries.len()),
            |s| &mut s.library.query,
        )
    };
    let list_h =
        (height - BAND - SEARCH - FOOTER - if hub { browse::TOOLS_H } else { 0. }).max(60.);
    let panel = col()
        .key("library")
        .role("navigation")
        .label(if hub { "Firmware Hub" } else { "Library" })
        .instant_changes()
        .motion(Spring::NONE)
        .absolute(0., 0.)
        .size(WIDTH, height)
        .fill(c(PANEL))
        .border_sides([0., 1., 0., 0.], white(0.05))
        .child(el().w_full().h(BAND).window_drag())
        .child(
            el().w_full()
                .h(SEARCH)
                .px(GUTTER)
                .pb(GUTTER - 4.)
                .child(search),
        )
        .children(hub.then(|| browse::tools(s)))
        .child(
            col()
                .key(if hub { "hub-list" } else { "library-list" })
                .w_full()
                .h(list_h)
                .scroll(Default::default())
                .child(if hub { browse::list(s) } else { entries(s) }),
        );
    panel.child(
        el().w_full()
            .h(FOOTER)
            .px(GUTTER)
            .py(GUTTER)
            .border_sides([1., 0., 0., 0.], white(0.05))
            .child(if hub {
                browse::footer(s)
            } else {
                library_footer(s)
            }),
    )
}

pub fn label(name: &str, w: f32, h: f32) -> El {
    row()
        .size(w, h)
        .fill(c("#ebe5d8"))
        .radius(h * 0.06)
        .items_center()
        .child(el().w(w * 0.07).h_full().fill(c(stripe(name))))
        .child(
            text(name)
                .font(TextStyle::new(h * 0.34, 750.))
                .color(c("#1d1b19"))
                .truncate()
                .grow(1.)
                .px(w * 0.05),
        )
}
