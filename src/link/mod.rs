pub mod codec;
pub mod legacy;
pub mod sim;
pub mod stream;
pub mod wire;

pub use codec::{PIXELS, SIDE};
pub use stream::Stats;

use std::{sync::Arc, time::Instant};
use stream::{Phase, Stream};
use wire::Reply;

pub type Frame = Arc<[u16]>;

#[derive(Default)]
pub struct Display {
    stream: Stream,
    legacy: Option<legacy::Sender>,
    frame: Option<Frame>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Probing,
    Frames,
    Stock,
}

impl Display {
    pub fn protocol(&self) -> Protocol {
        match (self.stream.phase(), &self.legacy) {
            (_, Some(_)) => Protocol::Stock,
            (Phase::Streaming, None) => Protocol::Frames,
            _ => Protocol::Probing,
        }
    }

    pub fn stats(&self) -> Stats {
        self.stream.stats()
    }

    pub fn reconnect(&mut self) {
        self.legacy = None;
        self.stream.reconnect();
    }

    pub fn frame(&mut self, frame: Frame, now: Instant) {
        if let Some(legacy) = &mut self.legacy {
            legacy.update(self.frame.as_deref(), &frame);
        }
        self.stream.frame(frame.clone(), now);
        self.frame = Some(frame);
    }

    pub fn receive(&mut self, reply: Reply, now: Instant) {
        match (&mut self.legacy, reply) {
            (Some(legacy), Reply::LegacyAck) => legacy.acknowledge(now),
            (Some(_), _) => {}
            (None, reply) => self.stream.receive(reply, now),
        }
    }

    pub fn poll(&mut self, now: Instant) -> Option<Vec<u8>> {
        if self.legacy.is_none() && self.stream.phase() == Phase::Unsupported {
            self.legacy = Some(legacy::Sender::new(now));
        }
        match &mut self.legacy {
            Some(legacy) => legacy.next(self.frame.as_deref()?, now),
            None => self.stream.poll(now),
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        match &self.legacy {
            Some(legacy) => self.frame.as_ref().map(|_| legacy.deadline()),
            None => self.stream.deadline(),
        }
    }
}
