use super::{BLOCK, HEIGHT, Host, Input, LINES, Led, Picture, WIDTH};
use crate::{diag::Event, link, paths};
use anyhow::{Result, bail};

const MAGIC: &[u8] = b"FM-1 Desktop fixture\n";
pub const SYNTH: &[u8] = b"FM-1 Desktop fixture\nTest Synth";
pub const CHECKERBOARD: &[u8] = b"FM-1 Desktop fixture\nCheckerboard";
pub const LIBRARY: [(&str, &[u8]); 2] = [("Checkerboard", CHECKERBOARD), ("Test Synth", SYNTH)];
pub const SAVE_BUTTON: i32 = 21;
pub const CRASH_BUTTON: i32 = 31;
const BARS: [u16; 8] = [
    0xffff, 0xffe0, 0x07ff, 0x07e0, 0xf81f, 0xf800, 0x001f, 0x0000,
];

pub fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

#[derive(Clone, Copy, PartialEq)]
enum Held {
    Key(i32),
    Button(i32),
    Note(u8),
}

pub struct Fixture {
    host: Host,
    synth: bool,
    held: Vec<Held>,
    dirty: bool,
    shown: Vec<u16>,
}

impl Fixture {
    pub fn boot(bytes: &[u8], host: Host) -> Self {
        host.diag().emit(Event::Log("fixture ready"));
        Self {
            host,
            synth: bytes != CHECKERBOARD,
            held: Vec::new(),
            dirty: false,
            shown: Vec::new(),
        }
    }

    pub fn input(&mut self, input: Input) -> Result<()> {
        let (held, down) = match input {
            Input::Key { id, down, .. } => (Held::Key(id), down),
            Input::Button { id, down } => {
                if down && id == CRASH_BUTTON {
                    bail!("Firmware halted: the fixture's crash button");
                }
                self.dirty |= down && id == SAVE_BUTTON;
                (Held::Button(id), down)
            }
            Input::Midi([status, note, velocity]) if matches!(status & 0xf0, 0x80 | 0x90) => {
                (Held::Note(note), status & 0xf0 == 0x90 && velocity > 0)
            }
            _ => return Ok(()),
        };
        self.held.retain(|h| *h != held);
        if down {
            self.held.push(held);
        }
        Ok(())
    }

    pub fn audio(&mut self, out: &mut [[f32; 2]; BLOCK]) -> Result<()> {
        out.fill(if self.synth { [0.5, -0.25] } else { [0.; 2] });
        Ok(())
    }

    pub fn picture(&mut self) -> Picture {
        let screen: Vec<u16> = (0..WIDTH * HEIGHT)
            .map(|i| {
                let (x, y) = (i % WIDTH, i / WIDTH);
                if !self.synth {
                    [0x2945, 0x04df][(x / 40 + y / 40) % 2]
                } else if i == 0 {
                    self.held.len() as u16
                } else if y < 220 {
                    BARS[x / 60]
                } else {
                    let v = (x / 15) as u16;
                    (v << 11) | (v << 6) | v
                }
            })
            .collect();
        let link = (screen != self.shown).then(|| {
            let margin = (WIDTH - HEIGHT) / 2;
            (0..link::PIXELS)
                .map(|i| {
                    let (x, y) = (i % link::SIDE, i / link::SIDE);
                    screen[y * HEIGHT / link::SIDE * WIDTH + margin + x * HEIGHT / link::SIDE]
                })
                .collect()
        });
        self.shown.clone_from(&screen);
        Picture {
            screen,
            link,
            leds: [Led::Off; LINES],
        }
    }

    pub fn flush(&mut self) -> Result<()> {
        if let Some(dir) = self.host.dir().filter(|_| self.dirty) {
            paths::replace(&dir.join("preset"), b"sound")?;
            self.dirty = false;
        }
        Ok(())
    }
}
