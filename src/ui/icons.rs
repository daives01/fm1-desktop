use rune::Icon;

macro_rules! stroke {
    ($name:ident, $id:literal, $body:literal) => {
        pub static $name: Icon = Icon {
            name: $id,
            view: 24.,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };
    };
}

stroke!(PLUS, "fm1-plus", r#"<path d="M12 5v14M5 12h14"/>"#);
stroke!(
    DOWNLOAD,
    "fm1-download",
    r#"<path d="M12 4v11M7 10l5 5 5-5M5 20h14"/>"#
);
stroke!(CHECK, "fm1-check", r#"<path d="M5 12.5l4.5 4.5L19 7.5"/>"#);
stroke!(
    UPDATE,
    "fm1-update",
    r#"<circle cx="12" cy="12" r="9"/><path d="M12 16.5v-9M8.5 11L12 7.5l3.5 3.5"/>"#
);
stroke!(
    REFRESH,
    "fm1-refresh",
    r#"<path d="M20 12a8 8 0 1 1-2.34-5.66L20 8.5"/><path d="M20 4v4.5h-4.5"/>"#
);
stroke!(BACK, "fm1-back", r#"<path d="M15 18l-6-6 6-6"/>"#);
stroke!(DOWN, "fm1-down", r#"<path d="M7 10l5 5 5-5"/>"#);
stroke!(
    LINK,
    "fm1-link",
    r#"<path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/>"#
);
stroke!(
    HUB,
    "fm1-hub",
    r#"<rect x="4" y="4" width="7" height="7" rx="1.5"/><rect x="13" y="4" width="7" height="7" rx="1.5"/><rect x="4" y="13" width="7" height="7" rx="1.5"/><rect x="13" y="13" width="7" height="7" rx="1.5"/>"#
);
stroke!(
    WAIT,
    "fm1-wait",
    r#"<path d="M6 12h.01M12 12h.01M18 12h.01" stroke-width="3"/>"#
);
