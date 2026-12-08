pub mod fixture;
mod host;
pub mod matrix;
mod native;

pub use fixture::Fixture;
pub use host::Host;
pub use matrix::{KEY0, KEYS, LINES, Led, Leds};
pub use native::Native;

use anyhow::Result;
use web_time::Instant;

pub const WIDTH: usize = 480;
pub const HEIGHT: usize = 320;
pub const BLOCK: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Key { id: i32, down: bool, velocity: f32 },
    Button { id: i32, down: bool },
    Encoder { id: i32, steps: f32 },
    Midi([u8; 3]),
    Master(u8),
}

impl Input {
    pub fn midi(bytes: &[u8]) -> Self {
        let mut packed = [0; 3];
        for (to, from) in packed.iter_mut().zip(bytes) {
            *to = *from;
        }
        Self::Midi(packed)
    }
}

pub struct Picture {
    pub screen: Vec<u16>,
    pub link: Option<Vec<u16>>,
    pub leds: Leds,
}

pub enum Firmware {
    Native(Box<Native>),
    Fixture(Fixture),
}

impl Firmware {
    pub fn boot(bytes: &[u8], host: Host, rate: u32) -> Result<Self> {
        if fixture::is(bytes) {
            Ok(Self::Fixture(Fixture::boot(bytes, host)))
        } else {
            Native::boot(bytes, host, rate).map(|fw| Self::Native(Box::new(fw)))
        }
    }

    pub fn set_rate(&mut self, rate: u32) {
        match self {
            Self::Native(fw) => fw.set_rate(rate),
            Self::Fixture(_) => {}
        }
    }

    pub fn input(&mut self, input: Input) -> Result<()> {
        match self {
            Self::Native(fw) => fw.input(input),
            Self::Fixture(fw) => fw.input(input),
        }
    }

    pub fn audio(&mut self, out: &mut [[f32; 2]; BLOCK]) -> Result<()> {
        match self {
            Self::Native(fw) => fw.audio(out),
            Self::Fixture(fw) => fw.audio(out),
        }
    }

    pub fn picture(&mut self) -> Result<Picture> {
        match self {
            Self::Native(fw) => fw.picture(),
            Self::Fixture(fw) => Ok(fw.picture()),
        }
    }

    pub fn flush(&mut self) -> Result<()> {
        match self {
            Self::Native(fw) => fw.flush(),
            Self::Fixture(fw) => fw.flush(),
        }
    }
}

pub fn check(bytes: &[u8]) -> Result<()> {
    if fixture::is(bytes) {
        return Ok(());
    }
    native::check(bytes)
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.
}

pub fn rgba(pixels: &[u16]) -> Vec<u8> {
    pixels
        .iter()
        .flat_map(|p| {
            let r = (p >> 11) as u8;
            let g = ((p >> 5) & 63) as u8;
            let b = (p & 31) as u8;
            [
                (r << 3) | (r >> 2),
                (g << 2) | (g >> 4),
                (b << 3) | (b >> 2),
                255,
            ]
        })
        .collect()
}
