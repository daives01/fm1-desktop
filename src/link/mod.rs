pub mod codec;
pub mod legacy;
pub mod sim;
pub mod stream;
pub mod wire;

pub use codec::{PIXELS, SIDE};
pub use stream::Stats;

use crate::firmware::Leds;
use std::sync::Arc;
use stream::Stream;
use web_time::Instant;
use wire::Reply;

pub type Frame = Arc<[u16]>;

#[derive(Clone, Debug, PartialEq)]
pub enum Mirror {
    Frame(Frame),
    Leds(Leds),
}

pub struct Display {
    mode: Mode,
    frame: Option<Frame>,
    leds: Option<Leds>,
}

enum Mode {
    Frames(Box<Stream>),
    Stock(legacy::Sender),
}

impl Default for Display {
    fn default() -> Self {
        Self {
            mode: Mode::Frames(Box::default()),
            frame: None,
            leds: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Probing,
    Frames,
    Stock,
}

impl Display {
    pub fn protocol(&self) -> Protocol {
        match &self.mode {
            Mode::Stock(_) => Protocol::Stock,
            Mode::Frames(stream) if stream.streaming() => Protocol::Frames,
            Mode::Frames(_) => Protocol::Probing,
        }
    }

    pub fn stats(&self) -> Stats {
        match &self.mode {
            Mode::Frames(stream) => stream.stats(),
            Mode::Stock(_) => Stats::default(),
        }
    }

    pub fn reconnect(&mut self) {
        match &mut self.mode {
            Mode::Frames(stream) => stream.reconnect(),
            Mode::Stock(_) => {
                let mut stream = Stream::default();
                if let Some(frame) = &self.frame {
                    stream.frame(frame.clone(), Instant::now());
                }
                if let Some(leds) = self.leds {
                    stream.leds(leds);
                }
                self.mode = Mode::Frames(Box::new(stream));
            }
        }
    }

    pub fn frame(&mut self, frame: Frame, now: Instant) {
        match &mut self.mode {
            Mode::Stock(legacy) => legacy.update(self.frame.as_deref(), &frame),
            Mode::Frames(stream) => stream.frame(frame.clone(), now),
        }
        self.frame = Some(frame);
    }

    pub fn leds(&mut self, leds: Leds) {
        if let Mode::Frames(stream) = &mut self.mode {
            stream.leds(leds);
        }
        self.leds = Some(leds);
    }

    pub fn receive(&mut self, reply: Reply, now: Instant) {
        match (&mut self.mode, reply) {
            (Mode::Stock(legacy), Reply::LegacyAck) => legacy.acknowledge(now),
            (Mode::Stock(_), _) => {}
            (Mode::Frames(stream), reply) => stream.receive(reply, now),
        }
    }

    pub fn poll(&mut self, now: Instant) -> Option<Vec<u8>> {
        if let Mode::Frames(stream) = &self.mode
            && stream.unsupported()
        {
            self.mode = Mode::Stock(legacy::Sender::new(now));
        }
        match &mut self.mode {
            Mode::Stock(legacy) => legacy.next(self.frame.as_deref()?, now),
            Mode::Frames(stream) => stream.poll(now),
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        match &self.mode {
            Mode::Stock(legacy) => self.frame.as_ref().map(|_| legacy.deadline()),
            Mode::Frames(stream) => stream.deadline(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::codec::tests::scene;

    #[test]
    fn a_silent_panel_falls_back_to_stock_until_it_reconnects() {
        let mut now = Instant::now();
        let mut display = Display::default();
        display.frame(scene(1).into(), now);
        let (mut greetings, mut last) = (0, None);
        while display.protocol() == Protocol::Probing {
            last = display.poll(now);
            greetings += usize::from(last == Some(wire::hello()));
            now += stream::GREETING_RETRY;
        }
        assert_eq!(greetings, usize::from(stream::GREETINGS));
        assert_eq!(display.protocol(), Protocol::Stock);
        assert!(
            last.is_some_and(|m| m != wire::hello()),
            "stock pixels follow"
        );
        display.reconnect();
        assert_eq!(display.protocol(), Protocol::Probing);
        assert_eq!(display.poll(now), Some(wire::hello()));
    }
}
