use super::{
    State,
    finish::c,
    library::{self, CONTROL_H, GUTTER, outline_button},
    parts::{BUSY, FAULT, LOUD, QUIET, RADIUS, body, caption, strong, white},
};
use crate::{catalog, hub, paths};
use rune::{El, TextEdit, col, el, row, text};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    thread,
};

pub const ATTRIBUTION_H: f32 = 44.;
const ROW_H: f32 = 44.;
const ACTION_W: f32 = 62.;

#[derive(Default)]
pub struct Browse {
    pub open: bool,
    pub query: TextEdit,
    catalog: hub::Catalog,
    installed: BTreeMap<String, hub::Installed>,
    queued: Vec<String>,
    working: bool,
    note: Option<String>,
    done: Arc<Mutex<Option<Result<(), String>>>>,
}

impl Browse {
    pub fn load() -> Self {
        Self {
            catalog: hub::load(paths::home()),
            installed: hub::installed(paths::home()),
            ..Self::default()
        }
    }

    pub fn demo() -> Self {
        let entry = |id: &str, name: &str, author: &str, kind: &str, version: &str, installs| {
            serde_json::json!({
                "id": id, "name": name, "author": author, "kind": kind, "version": version,
                "pkg": format!("fw/{id}.fwsc"), "devices": ["m-vave-fm-1"], "size": 1,
                "sha256": "0".repeat(64), "installs": installs,
            })
        };
        let value = serde_json::json!({
            "license": {"attribution": "Firmware list: The Firmware Hub – https://thefirmwarehub.com"},
            "firmwares": [
                entry("felucca", "Felucca", "Jonas Karlsson", "synth", "1.8.4", 4210),
                entry("zp12", "zp12", "zvenson", "drums", "3.0", 550),
                entry("atek303", "ATEK303", "atek", "bass", "1.6.1", 1320),
                entry("jiant", "JIANT FM", "jiant", "synth", "0.9", 870),
                entry("loopy", "Loopy", "mira", "sampler", "2.1", 96),
                entry("pad-garden", "Pad Garden", "ola", "ambient", "0.3", 41),
            ],
        });
        let web = |id: &str, name: &str, version: &str, kind: &str| {
            serde_json::json!({
                "id": id, "name": name, "version": version, "kind": kind, "author": "web",
                "installs": 200, "file": format!("firmware/{id}.wasm?v=20261203125136"),
            })
        };
        let web = serde_json::json!([
            web("felucca-vibe", "Felucca", "1.8.4", "synth"),
            web("atek303", "ATEK-303", "1.6.1", "bass"),
            web("echofield-vibe", "ECHOFIELD", "1.0.0", "synth"),
        ]);
        let installed = |source, version: &str, stamp: &str| hub::Installed {
            source,
            version: version.into(),
            sha256: "0".repeat(64),
            stamp: stamp.into(),
        };
        Self {
            open: true,
            catalog: hub::Catalog::parse(value.to_string().as_bytes(), web.to_string().as_bytes())
                .unwrap_or_default(),
            installed: BTreeMap::from([
                (
                    "felucca".into(),
                    installed(hub::Source::Wasm, "1.8.0", "20261101000000"),
                ),
                ("zp12".into(), installed(hub::Source::Native, "3.0", "")),
                (
                    "atek303".into(),
                    installed(hub::Source::Wasm, "1.6.1", "20261203125136"),
                ),
            ]),
            queued: vec!["jiant".into()],
            working: true,
            ..Self::default()
        }
    }

    pub fn reload(&mut self) {
        self.catalog = hub::load(paths::home());
        self.installed = hub::installed(paths::home());
    }

    pub fn catalog_len(&self) -> usize {
        self.catalog.items.len()
    }

    pub fn updates(&self) -> usize {
        self.catalog.updates(&self.installed).len()
    }
}

impl State {
    fn work(
        &mut self,
        queue: Vec<String>,
        job: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
    ) {
        if self.browse.working {
            return;
        }
        self.browse.working = true;
        self.browse.queued = queue;
        self.browse.note = None;
        let done = self.browse.done.clone();
        let wake = self.player.wake.clone();
        thread::spawn(move || {
            let result = job().map_err(|e| format!("{e:#}"));
            *done.lock().unwrap() = Some(result);
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub fn refresh_hub(&mut self) {
        self.work(Vec::new(), || hub::refresh(paths::home()));
    }

    fn get_hub(&mut self, items: Vec<hub::Item>) {
        let diag = self.dev.diag.clone();
        let queue = items.iter().map(|item| item.id.clone()).collect();
        self.work(queue, move || {
            let mut first = None;
            for item in &items {
                if let Err(e) = hub::get(paths::home(), item, &diag) {
                    first.get_or_insert(e.context(item.id.clone()));
                }
            }
            first.map_or(Ok(()), Err)
        });
    }

    fn update_all(&mut self) {
        let items = self
            .browse
            .catalog
            .updates(&self.browse.installed)
            .into_iter()
            .cloned()
            .collect();
        self.get_hub(items);
    }

    pub fn settle_hub(&mut self) -> bool {
        let Some(result) = self.browse.done.lock().unwrap().take() else {
            return false;
        };
        self.browse.working = false;
        self.browse.queued.clear();
        self.browse.note = result.err();
        self.browse.reload();
        self.relist();
        true
    }

    pub fn set_browse(&mut self, on: bool) {
        self.browse.open = on;
        self.library.hover = None;
        self.library.confirm = None;
    }

    pub fn relist(&mut self) {
        let path = |s: &Self, i: Option<usize>| {
            i.and_then(|i| s.library.entries.get(i))
                .map(|entry| entry.path.clone())
        };
        let (selected, last_out) = (
            path(self, self.library.selected),
            path(self, self.library.last_out),
        );
        self.library.entries = catalog::list(paths::home(), &self.library.favorites);
        let find = |s: &Self, path: Option<std::path::PathBuf>| {
            path.and_then(|path| s.library.entries.iter().position(|e| e.path == path))
        };
        self.library.selected = find(self, selected);
        self.library.last_out = find(self, last_out);
    }
}

fn count(n: u64) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.)
    } else {
        n.to_string()
    }
}

fn action(s: &State, item: &hub::Item) -> El {
    let installed = s.browse.installed.get(&item.id);
    let update = installed.is_some_and(|i| item.is_update(i));
    let button = |label: &'static str, tone: &str| {
        let item = item.clone();
        el().key(format!("hub-get-{}", item.id))
            .role("button")
            .label(format!("{label} {}", item.name))
            .focusable(true)
            .size(ACTION_W, 24.)
            .radius(RADIUS)
            .center()
            .border(1., white(0.14))
            .hover_fill(white(0.06))
            .press_fill(white(0.1))
            .focus_ring(2., 2., c(LOUD))
            .on_press(move |s: &mut State| s.get_hub(vec![item.clone()]))
            .child(text(label).font(strong()).color(c(tone)))
    };
    let note = |label: &'static str| {
        el().size(ACTION_W, 24.)
            .center()
            .child(text(label).font(caption()).color(c(QUIET)))
    };
    if s.browse.queued.contains(&item.id) {
        note("Getting…")
    } else if update {
        button("Update", BUSY)
    } else if installed.is_some() {
        note("Installed")
    } else {
        button("Get", LOUD)
    }
}

fn item_row(s: &State, item: &hub::Item) -> El {
    let mut meta = vec![
        item.author.clone(),
        item.kind.clone(),
        format!("v{}", item.version),
    ];
    if item.beta {
        meta.push("beta".into());
    }
    if item.source() == hub::Source::Wasm {
        meta.push("wasm".into());
    }
    meta.push(format!("{} installs", count(item.installs)));
    meta.retain(|part| !part.is_empty());
    let favorite = s.library.favorites.contains(&item.id);
    let hovered = s.library.hover.as_deref() == Some(item.id.as_str());
    let line = row()
        .key(format!("hub-{}", item.id))
        .w_full()
        .h(ROW_H)
        .px(10.)
        .gap(8.)
        .items_center()
        .radius(RADIUS)
        .hover_fill(white(0.04))
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(2.)
                .child(
                    text(&item.name)
                        .font(strong())
                        .color(c("#cfc9c4"))
                        .truncate(),
                )
                .child(
                    text(meta.join(" · "))
                        .font(caption())
                        .color(c(QUIET))
                        .truncate(),
                ),
        )
        .children((favorite || hovered).then(|| {
            let id = item.id.clone();
            library::star(format!("hub-star-{id}"), &item.name, favorite, move |s| {
                s.favorite(&id)
            })
        }))
        .child(action(s, item));
    library::hover_row(line, item.id.clone())
}

pub fn list(s: &State) -> El {
    let query = s.browse.query.text.trim().to_lowercase();
    let mut list = col().w_full().gap(1.).px(GUTTER).py(4.);
    let updates = s.browse.updates();
    if updates > 0 {
        list = list.child(
            el().key("hub-update-all")
                .role("button")
                .label("Update all")
                .focusable(true)
                .w_full()
                .h(CONTROL_H)
                .radius(RADIUS)
                .center()
                .mb(4.)
                .border(1., white(0.14))
                .hover_fill(white(0.06))
                .press_fill(white(0.1))
                .focus_ring(2., 2., c(LOUD))
                .on_press(|s: &mut State| s.update_all())
                .child(
                    text(format!("Update all ({updates})"))
                        .font(strong())
                        .color(c(BUSY)),
                ),
        );
    }
    if let Some(note) = &s.browse.note {
        list = list.child(
            text(note)
                .font(caption())
                .color(c(FAULT))
                .wrap()
                .px(10.)
                .py(6.),
        );
    }
    let mut matches = 0;
    let (starred, others): (Vec<_>, Vec<_>) = s
        .browse
        .catalog
        .items
        .iter()
        .filter(|item| item.search().contains(&query))
        .partition(|item| s.library.favorites.contains(&item.id));
    for item in starred.into_iter().chain(others) {
        matches += 1;
        list = list.child(item_row(s, item));
    }
    if matches == 0 {
        let hint = if !s.browse.catalog.items.is_empty() {
            format!("Nothing matches “{}”.", s.browse.query.text.trim())
        } else if s.browse.working {
            "Loading the catalog…".to_string()
        } else {
            "No catalog yet. Press Refresh.".to_string()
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
    list
}

pub fn attribution(s: &State) -> El {
    let line = if s.browse.catalog.attribution.is_empty() {
        format!("Firmware list: The Firmware Hub – {}", hub::SITE)
    } else {
        s.browse.catalog.attribution.clone()
    };
    el().key("hub-attribution")
        .href(hub::SITE)
        .label(line.clone())
        .w_full()
        .h(ATTRIBUTION_H)
        .px(GUTTER)
        .py(6.)
        .border_sides([1., 0., 0., 0.], white(0.05))
        .child(text(line).font(caption()).color(c(QUIET)).wrap().w_full())
}

pub fn footer(s: &State) -> El {
    row()
        .w_full()
        .gap(8.)
        .child(
            outline_button("hub-back", "Library")
                .grow(1.)
                .on_press(|s: &mut State| s.set_browse(false)),
        )
        .child(
            outline_button(
                "hub-refresh",
                if s.browse.working && s.browse.queued.is_empty() {
                    "Refreshing…"
                } else {
                    "Refresh"
                },
            )
            .grow(1.)
            .on_press(|s: &mut State| s.refresh_hub()),
        )
}
