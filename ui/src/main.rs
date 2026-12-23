#[cfg(not(target_arch = "wasm32"))]
mod native;
mod ui;
#[cfg(target_arch = "wasm32")]
mod web;

mod session {
    #[derive(Clone, Copy, PartialEq)]
    pub enum Tone {
        Idle,
        Fault,
    }
    pub struct Status {
        pub tone: Tone,
        pub text: String,
    }
    impl Status {
        pub fn new(tone: Tone, text: impl Into<String>) -> Self {
            Self {
                tone,
                text: text.into(),
            }
        }
    }
}
mod catalog {
    #[derive(Default)]
    pub struct Entry {
        pub name: String,
        pub key: String,
        pub favorite: bool,
        pub update: bool,
        #[cfg(target_arch = "wasm32")]
        pub bytes: Vec<u8>,
    }
}
mod firmware {
    pub const KEY0: i32 = 53;
    #[derive(Clone, Copy)]
    pub enum Led {
        Off,
        Glow,
        Lit,
    }
    pub enum Input {
        Key { id: i32, down: bool },
        Button { id: i32, down: bool },
        Encoder { id: i32, steps: f32 },
        Master(u8),
    }
    pub mod matrix {
        pub fn key_line(id: i32) -> Option<u8> {
            (0..27).contains(&id).then(|| 14 + id as u8)
        }
        pub fn button_line(id: i32) -> Option<u8> {
            [7, 8, 10, 11, 12, 13, 15, 1, 16, 2, 14, 0, 23, 21]
                .iter()
                .position(|&v| v == id)
                .map(|v| v as u8)
        }
    }
}
fn main() {
    #[cfg(not(target_arch = "wasm32"))]
    native::dispatch();
    ui::run()
}
