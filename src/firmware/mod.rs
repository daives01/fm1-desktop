mod abi;
mod host;
mod native;
mod vibe;
#[cfg_attr(target_arch = "wasm32", path = "browser.rs")]
mod wasm;

pub use abi::{BLOCK, HEIGHT, Input, Parameter, Touch, WIDTH};
pub use host::{Files, Host};
pub use native::{Native, check as check_package};
pub use vibe::Vibe;
pub use wasm::Fault;
#[cfg(target_arch = "wasm32")]
pub use wasm::prepare;

use abi::{Export, Val};
use anyhow::Result;
use web_time::Instant;

pub trait Guest: Send {
    fn has(&self, export: Export) -> bool;
    fn call(&mut self, export: Export, args: &[Val]) -> Result<Option<Val>>;
    fn read(&mut self, at: usize, out: &mut [u8]) -> Option<()>;
    fn memory_size(&mut self) -> usize;
    fn host(&mut self) -> &mut Host;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Profile {
    #[default]
    Vibe,
    Fm1,
}

const FM1_PORT: &[u8] = b" on VIBE (tools/fm1)";

impl Profile {
    pub fn of(bytes: &[u8]) -> Self {
        if !bytes.starts_with(b"\0asm") || bytes.windows(FM1_PORT.len()).any(|w| w == FM1_PORT) {
            Self::Fm1
        } else {
            Self::Vibe
        }
    }
}

pub struct Picture {
    pub screen: Vec<u16>,
    pub link: Option<Vec<u16>>,
    pub stage: Option<Vec<u16>>,
}

pub enum Firmware {
    Vibe(Vibe),
    Native(Box<Native>),
}

impl Firmware {
    pub fn boot(bytes: &[u8], host: Host, rate: u32) -> Result<Self> {
        if bytes.starts_with(b"\0asm") {
            Vibe::boot(bytes, host, rate).map(Self::Vibe)
        } else {
            Native::boot(bytes, host, rate).map(|fw| Self::Native(Box::new(fw)))
        }
    }

    pub fn set_rate(&mut self, rate: u32) -> bool {
        match self {
            Self::Vibe(fw) => fw.set_rate(rate),
            Self::Native(fw) => fw.set_rate(rate),
        }
    }

    pub fn input(&mut self, input: Input) -> Result<()> {
        match self {
            Self::Vibe(fw) => fw.input(input),
            Self::Native(fw) => fw.input(input),
        }
    }

    pub fn audio(&mut self, out: &mut [[f32; 2]; BLOCK]) -> Result<()> {
        match self {
            Self::Vibe(fw) => fw.audio(out),
            Self::Native(fw) => fw.audio(out),
        }
    }

    pub fn picture(&mut self) -> Result<Picture> {
        match self {
            Self::Vibe(fw) => fw.picture(),
            Self::Native(fw) => fw.picture(),
        }
    }

    pub fn stage_size(&self) -> Option<(u32, u32)> {
        match self {
            Self::Vibe(fw) => fw.stage_size(),
            Self::Native(_) => None,
        }
    }

    pub fn parameters(&mut self) -> Result<Vec<Parameter>> {
        match self {
            Self::Vibe(fw) => fw.parameters(),
            Self::Native(_) => Ok(Vec::new()),
        }
    }

    pub fn save(&mut self) -> Result<()> {
        match self {
            Self::Vibe(fw) => fw.save(),
            Self::Native(fw) => fw.flush(),
        }
    }

    pub fn flush(&mut self) -> Result<()> {
        match self {
            Self::Vibe(fw) => fw.flush(),
            Self::Native(fw) => fw.flush(),
        }
    }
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

pub mod fixtures {
    pub const SYNTH: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/synth.wasm"));
    pub const PLAIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/plain.wasm"));
    pub const LIBRARY: [(&str, &[u8]); 2] = [("Checkerboard", PLAIN), ("Test Synth", SYNTH)];
}
