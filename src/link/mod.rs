pub mod codec;
pub mod sim;
pub mod stream;
pub mod wire;

pub use stream::{Stats, Stream};

use crate::firmware::Leds;
use std::sync::Arc;

pub type Frame = Arc<[u16]>;

#[derive(Clone, Debug, PartialEq)]
pub enum Mirror {
    Frame(Frame),
    Leds(Leds),
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Probing,
    Frames,
}
