use rune::Color;

#[derive(Clone, Copy)]
pub struct Finish {
    pub name: &'static str,
    pub body: &'static str,
    pub rubber: &'static str,
    pub print: &'static str,
    pub legend: &'static str,
}

pub const FINISHES: [Finish; 6] = [
    Finish {
        name: "Orange",
        body: "#e2542b",
        rubber: "#a9432f",
        print: "#fff0e8",
        legend: "#4a170d",
    },
    Finish {
        name: "White Blue",
        body: "#ece8e0",
        rubber: "#33435c",
        print: "#1d1d21",
        legend: "#9fb0c8",
    },
    Finish {
        name: "Black",
        body: "#2e2f2f",
        rubber: "#1f2020",
        print: "#e4e4e4",
        legend: "#d2d2d2",
    },
    Finish {
        name: "Black Green",
        body: "#2a2a2b",
        rubber: "#79c9bd",
        print: "#e8e8e8",
        legend: "#1e4b44",
    },
    Finish {
        name: "Cool Gray",
        body: "#d6cec6",
        rubber: "#2c3031",
        print: "#26282a",
        legend: "#c8cbcc",
    },
    Finish {
        name: "Purple",
        body: "#b48ac8",
        rubber: "#5b4b9c",
        print: "#fbf7ff",
        legend: "#efe9ff",
    },
];

#[cfg(not(target_arch = "wasm32"))]
pub fn by_name(name: &str) -> usize {
    FINISHES
        .iter()
        .position(|f| f.name.eq_ignore_ascii_case(name))
        .unwrap_or(0)
}

pub fn c(hex: &str) -> Color {
    ca(hex, 1.)
}

pub fn ca(hex: &str, a: f32) -> Color {
    let channel = |at: usize| {
        let value = f32::from(u8::from_str_radix(&hex[at..at + 2], 16).unwrap_or(0)) / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    Color {
        r: channel(1),
        g: channel(3),
        b: channel(5),
        a,
    }
}

pub fn shade(color: Color, k: f32) -> Color {
    let f = |v: f32| {
        if k <= 1. {
            v * k
        } else {
            v + (1. - v) * (k - 1.)
        }
    };
    Color {
        r: f(color.r),
        g: f(color.g),
        b: f(color.b),
        a: color.a,
    }
}

pub fn is_light(color: Color) -> bool {
    0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b > 0.3
}
