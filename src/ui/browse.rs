use super::{
    State,
    finish::c,
    icons,
    library::{self, CONTROL_H, GUTTER},
    parts::{BUSY, FAULT, LOUD, QUIET, RADIUS, body, caption, strong, white},
};
use crate::{catalog, hub, paths};
use rune::{El, TextEdit, col, el, row, text};
#[cfg(not(target_arch = "wasm32"))]
use std::thread;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

pub const TOOLS_H: f32 = 30.;
const STARTER: &str = "sloop";
const ROW_H: f32 = 44.;
const ACTION: f32 = 28.;

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Sort {
    #[default]
    Popular,
    Newest,
    Name,
}

impl Sort {
    const ALL: [Sort; 3] = [Sort::Popular, Sort::Newest, Sort::Name];
    fn id(self) -> &'static str {
        match self {
            Sort::Popular => "popular",
            Sort::Newest => "newest",
            Sort::Name => "name",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Sort::Popular => "Most popular",
            Sort::Newest => "Newest",
            Sort::Name => "Name",
        }
    }
    fn short(self) -> &'static str {
        match self {
            Sort::Popular => "Popular",
            Sort::Newest => "Newest",
            Sort::Name => "Name",
        }
    }
}

#[derive(Default)]
pub struct Browse {
    pub open: bool,
    pub query: TextEdit,
    catalog: hub::Catalog,
    installed: BTreeMap<String, hub::Installed>,
    queued: Vec<String>,
    kind: Option<String>,
    sort: Sort,
    expanded: Option<String>,
    working: bool,
    note: Option<String>,
    done: Arc<Mutex<Option<Result<(), String>>>>,
    insert: Option<String>,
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
                "what": format!("{name} is a {kind} for the FM-1, with its own sounds, patterns and a page for each part."),
                "source": format!("https://github.com/{author}/{id}"),
            })
        };
        let value = serde_json::json!({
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
            expanded: Some("atek303".into()),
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
    fn begin(&mut self, queue: Vec<String>) -> bool {
        if self.browse.working {
            return false;
        }
        self.browse.working = true;
        self.browse.queued = queue;
        self.browse.note = None;
        true
    }

    fn finisher(&self) -> impl FnOnce(anyhow::Result<()>) + Send + 'static {
        let done = self.browse.done.clone();
        let wake = self.player.wake.clone();
        move |result| {
            *done.lock().unwrap() = Some(result.map_err(|e| format!("{e:#}")));
            if let Some(wake) = wake {
                wake();
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn work(
        &mut self,
        queue: Vec<String>,
        job: impl FnOnce() -> anyhow::Result<()> + Send + 'static,
    ) {
        if self.begin(queue) {
            let finish = self.finisher();
            thread::spawn(move || finish(job()));
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn work(
        &mut self,
        queue: Vec<String>,
        job: impl Future<Output = anyhow::Result<()>> + 'static,
    ) {
        if self.begin(queue) {
            let finish = self.finisher();
            wasm_bindgen_futures::spawn_local(async move { finish(job.await) });
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn get_starter(&mut self) {
        let diag = self.dev.diag.clone();
        self.browse.insert = Some(STARTER.into());
        self.work(vec![STARTER.into()], move || {
            let home = paths::home();
            if hub::load(home).find(STARTER).is_none() {
                hub::refresh(home)?;
            }
            hub::get(home, &starter(home)?, &diag).map(drop)
        });
    }

    #[cfg(target_arch = "wasm32")]
    pub fn get_starter(&mut self) {
        let diag = self.dev.diag.clone();
        self.browse.insert = Some(STARTER.into());
        self.work(vec![STARTER.into()], async move {
            let home = paths::home();
            if hub::load(home).find(STARTER).is_none() {
                hub::refresh(home).await?;
            }
            hub::get(home, &starter(home)?, &diag).await.map(drop)
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn refresh_hub(&mut self) {
        self.work(Vec::new(), || hub::refresh(paths::home()));
    }

    #[cfg(target_arch = "wasm32")]
    pub fn refresh_hub(&mut self) {
        self.work(Vec::new(), hub::refresh(paths::home()));
    }

    #[cfg(not(target_arch = "wasm32"))]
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

    #[cfg(target_arch = "wasm32")]
    fn get_hub(&mut self, items: Vec<hub::Item>) {
        let diag = self.dev.diag.clone();
        let queue = items.iter().map(|item| item.id.clone()).collect();
        self.work(queue, async move {
            let mut first = None;
            for item in &items {
                if let Err(e) = hub::get(paths::home(), item, &diag).await {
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
        let insert = self.browse.insert.take().filter(|_| result.is_ok());
        self.browse.note = result.err();
        self.browse.reload();
        self.relist();
        if let Some(i) = insert
            .filter(|_| self.library.selected.is_none())
            .and_then(|key| self.library.entries.iter().position(|e| e.key == key))
        {
            self.start(i);
        }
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

fn starter(home: &std::path::Path) -> anyhow::Result<hub::Item> {
    hub::load(home)
        .find(STARTER)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("SLOOP is not in the Firmware Hub"))
}

fn count(n: u64) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.)
    } else {
        n.to_string()
    }
}

fn title_case(kind: &str) -> String {
    let mut chars = kind.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_else(|| "Other".into())
}

fn glyph(icon: &'static rune::Icon, size: f32, tone: rune::Color) -> El {
    rune::icon(icon, size).color(tone)
}

fn action(s: &State, item: &hub::Item) -> El {
    let installed = s.browse.installed.get(&item.id);
    let update = installed.is_some_and(|i| item.is_update(i));
    let slot = || el().size(ACTION, ACTION).radius(RADIUS).center();
    if s.browse.queued.contains(&item.id) {
        return slot()
            .help("Getting…")
            .child(glyph(&icons::WAIT, 16., c(QUIET)));
    }
    if installed.is_some() && !update {
        return slot()
            .help("In your library")
            .child(glyph(&icons::CHECK, 14., c(QUIET)));
    }
    let (label, icon, tone) = if update {
        ("Update", &icons::UPDATE, BUSY)
    } else {
        ("Get", &icons::DOWNLOAD, LOUD)
    };
    let target = item.clone();
    slot()
        .key(format!("hub-get-{}", item.id))
        .role("button")
        .label(format!("{label} {}", item.name))
        .help(label)
        .focusable(true)
        .fill(white(0.06))
        .hover_fill(white(0.12))
        .press_fill(white(0.16))
        .focus_ring(2., 2., c(LOUD))
        .on_press(move |s: &mut State| s.get_hub(vec![target.clone()]))
        .child(glyph(icon, 15., c(tone)))
}

fn details(item: &hub::Item) -> El {
    let mut facts = vec![format!("v{}", item.version)];
    if item.beta {
        facts.push("beta".into());
    }
    facts.push(format!("{} installs", count(item.installs)));
    let mut card = col().w_full().gap(6.).pl(10.).pr(10.).pb(10.);
    if !item.what.is_empty() {
        card = card.child(
            text(&item.what)
                .font(caption())
                .color(c("#b5afaa"))
                .wrap()
                .w_full(),
        );
    }
    let mut line = row().w_full().gap(6.).items_center().child(
        text(facts.join(" · "))
            .font(caption())
            .color(c(QUIET))
            .grow(1.)
            .shrink()
            .truncate(),
    );
    if !item.link.is_empty() {
        line = line.child(
            row()
                .key(format!("hub-source-{}", item.id))
                .href(&item.link)
                .label(format!("{} source", item.name))
                .help(item.link.clone())
                .gap(3.)
                .items_center()
                .child(text("Source").font(caption()).color(c(LOUD)))
                .child(glyph(&icons::LINK, 11., c(LOUD))),
        );
    }
    card.child(line)
}

fn item_row(s: &State, item: &hub::Item) -> El {
    let favorite = s.library.favorites.contains(&item.id);
    let hovered = s.library.hover.as_deref() == Some(item.id.as_str());
    let open = s.browse.expanded.as_deref() == Some(item.id.as_str());
    let id = item.id.clone();
    let meta = row()
        .w_full()
        .gap(5.)
        .items_center()
        .child(
            text(title_case(&item.kind))
                .font(caption())
                .color(c(library::stripe(&item.kind))),
        )
        .child(
            text(format!("{} · {}", item.author, count(item.installs)))
                .font(caption())
                .color(c(QUIET))
                .truncate()
                .shrink(),
        );
    let line = row()
        .w_full()
        .h(ROW_H)
        .pl(10.)
        .pr(8.)
        .gap(6.)
        .items_center()
        .child(
            col()
                .key(format!("hub-open-{}", item.id))
                .role("button")
                .label(format!("{}, details", item.name))
                .focusable(true)
                .grow(1.)
                .shrink()
                .gap(2.)
                .on_press(move |s: &mut State| {
                    s.browse.expanded =
                        (s.browse.expanded.as_deref() != Some(id.as_str())).then(|| id.clone());
                })
                .child(
                    text(&item.name)
                        .font(strong())
                        .color(c("#cfc9c4"))
                        .truncate(),
                )
                .child(meta),
        )
        .children((favorite || hovered).then(|| {
            let id = item.id.clone();
            library::star(format!("hub-star-{id}"), &item.name, favorite, move |s| {
                s.favorite(&id)
            })
        }))
        .child(action(s, item));
    let card = col()
        .key(format!("hub-{}", item.id))
        .w_full()
        .radius(RADIUS)
        .fill(if open { white(0.04) } else { white(0.) })
        .hover_fill(white(if open { 0.05 } else { 0.03 }))
        .child(line)
        .children(open.then(|| details(item)));
    library::hover_row(card, item.id.clone())
}

fn kinds(catalog: &hub::Catalog) -> Vec<(String, usize)> {
    let mut counts = BTreeMap::<String, usize>::new();
    for item in &catalog.items {
        *counts.entry(item.kind.clone()).or_default() += 1;
    }
    let mut kinds: Vec<_> = counts.into_iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    kinds
}

fn menu_button(key: &'static str, label: String, help: &'static str) -> El {
    row()
        .key(key)
        .role("button")
        .label(format!("{help}: {label}"))
        .help(help)
        .focusable(true)
        .h(24.)
        .px(8.)
        .gap(3.)
        .radius(6.)
        .items_center()
        .hover_fill(white(0.06))
        .press_fill(white(0.1))
        .focus_ring(2., 1., c(LOUD))
        .child(text(label).font(caption()).color(c(LOUD)))
        .child(glyph(&icons::DOWN, 11., c(QUIET)))
}

pub fn tools(s: &State) -> El {
    let kind = s
        .browse
        .kind
        .as_deref()
        .map_or_else(|| "All types".to_string(), title_case);
    let kind_menu = menu_button("hub-kind", kind, "Type").on_press_tx(|s: &mut State, tx| {
        let current = s.browse.kind.clone().unwrap_or_default();
        let total = s.browse.catalog.items.len();
        let options = std::iter::once((String::new(), format!("All types  {total}"))).chain(
            kinds(&s.browse.catalog)
                .into_iter()
                .map(|(kind, n)| (kind.clone(), format!("{}  {n}", title_case(&kind)))),
        );
        tx.popup_menu(
            rune::PopupMenu::picker(options, &current),
            "hub-kind",
            |s: &mut State, picked, _| {
                if let Some(kind) = picked {
                    s.browse.kind = (!kind.is_empty()).then(|| kind.to_owned());
                }
            },
        );
    });
    let sort_menu = menu_button("hub-sort", s.browse.sort.short().into(), "Sort").on_press_tx(
        |s: &mut State, tx| {
            let options = Sort::ALL.map(|sort| (sort.id(), sort.title()));
            tx.popup_menu(
                rune::PopupMenu::picker(options, s.browse.sort.id()),
                "hub-sort",
                |s: &mut State, picked, _| {
                    if let Some(sort) = Sort::ALL.into_iter().find(|sort| Some(sort.id()) == picked)
                    {
                        s.browse.sort = sort;
                    }
                },
            );
        },
    );
    row()
        .w_full()
        .h(TOOLS_H)
        .px(GUTTER - 6.)
        .pb(6.)
        .items_center()
        .justify_between()
        .child(kind_menu)
        .child(sort_menu)
}

pub fn list(s: &State) -> El {
    let query = s.browse.query.text.trim().to_lowercase();
    let mut list = col().w_full().gap(1.).px(GUTTER).py(4.);
    let updates = s.browse.updates();
    if updates > 0 {
        list = list.child(
            row()
                .key("hub-update-all")
                .role("button")
                .label("Update all")
                .focusable(true)
                .w_full()
                .h(CONTROL_H)
                .radius(RADIUS)
                .gap(6.)
                .center()
                .mb(4.)
                .fill(white(0.05))
                .hover_fill(white(0.09))
                .press_fill(white(0.13))
                .focus_ring(2., 2., c(LOUD))
                .on_press(|s: &mut State| s.update_all())
                .child(glyph(&icons::UPDATE, 14., c(BUSY)))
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
    let mut shown: Vec<&hub::Item> = s
        .browse
        .catalog
        .items
        .iter()
        .filter(|item| s.browse.kind.as_ref().is_none_or(|kind| &item.kind == kind))
        .filter(|item| item.search().contains(&query))
        .collect();
    match s.browse.sort {
        Sort::Popular => (),
        Sort::Newest => shown.sort_by(|a, b| b.added.cmp(&a.added)),
        Sort::Name => shown.sort_by_key(|item| item.name.to_lowercase()),
    }
    shown.sort_by_key(|item| !s.library.favorites.contains(&item.id));
    for item in &shown {
        list = list.child(item_row(s, item));
    }
    if shown.is_empty() {
        let hint = if !s.browse.catalog.items.is_empty() {
            "Nothing matches.".to_string()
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

pub fn footer(s: &State) -> El {
    let refreshing = s.browse.working && s.browse.queued.is_empty();
    row()
        .w_full()
        .gap(8.)
        .items_center()
        .child(
            library::footer_button("hub-back", "Library", &icons::BACK)
                .pr(12.)
                .on_press(|s: &mut State| s.set_browse(false)),
        )
        .child(
            row()
                .key("hub-site")
                .href(hub::SITE)
                .label("The Firmware Hub website")
                .help(hub::SITE)
                .grow(1.)
                .gap(4.)
                .justify_center()
                .items_center()
                .child(text("The Firmware Hub").font(caption()).color(c(QUIET)))
                .child(glyph(&icons::LINK, 10., c(QUIET))),
        )
        .child(
            library::icon_button(
                "hub-refresh",
                if refreshing {
                    "Refreshing…"
                } else {
                    "Refresh the catalog"
                },
                glyph(
                    &icons::REFRESH,
                    15.,
                    c(if refreshing { BUSY } else { LOUD }),
                ),
            )
            .size(CONTROL_H, CONTROL_H)
            .fill(white(0.06))
            .on_press(|s: &mut State| s.refresh_hub()),
        )
}
