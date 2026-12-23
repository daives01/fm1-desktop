use super::{
    State,
    finish::c,
    icons, library,
    parts::{LOUD, QUIET, body},
};
use rune::{El, TextEdit, col, row, text};
pub const TOOLS_H: f32 = 30.;
#[derive(Default)]
pub struct Browse {
    pub open: bool,
    pub query: TextEdit,
    pub items: Vec<serde_json::Value>,
    pub busy: String,
}
impl Browse {
    pub fn catalog_len(&self) -> usize {
        self.items.len()
    }
}
pub fn tools(s: &State) -> El {
    text(if s.browse.busy.is_empty() {
        "Firmware Hub"
    } else {
        "Downloading…"
    })
    .font(body())
    .color(c(QUIET))
    .px(12.)
}
pub fn list(s: &State) -> El {
    let mut list = col().w_full().px(12.).gap(4.);
    let query = s.browse.query.text.to_lowercase();
    for item in &s.browse.items {
        if !item["search"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase()
            .contains(&query)
        {
            continue;
        }
        let id = item["id"].as_str().unwrap_or_default().to_owned();
        let (icon, label) = match s.library.entries.iter().find(|e| e.key == id) {
            Some(e) if e.update => (&icons::UPDATE, "Update"),
            Some(_) => (&icons::CHECK, "Play"),
            None if s.browse.busy == id => (&icons::WAIT, "Waiting"),
            None => (&icons::DOWNLOAD, "Get"),
        };
        let name = item["name"].as_str().unwrap_or_default();
        list = list.child(
            row()
                .key(format!("get-{id}"))
                .w_full()
                .h(32.)
                .items_center()
                .role("button")
                .label(name)
                .on_press(move |s: &mut State| s.command("get", &id))
                .child(text(name).font(body()).color(c(LOUD)).grow(1.))
                .child(rune::icon(icon, 13.).color(c(QUIET)))
                .child(text(label).font(body()).color(c(QUIET))),
        );
    }
    list
}
pub fn footer(_: &State) -> El {
    row()
        .gap(8.)
        .child(
            library::footer_button("back", "Back", &icons::BACK).on_press(|s: &mut State| {
                s.browse.open = false;
                s.command("back", "")
            }),
        )
        .child(
            library::footer_button("refresh", "Refresh", &icons::REFRESH)
                .on_press(|s: &mut State| s.command("hub-retry", "")),
        )
}
