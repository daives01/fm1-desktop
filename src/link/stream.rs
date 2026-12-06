use super::{
    codec::{self, PIXELS},
    wire::{self, Reply, SEQUENCES},
};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

const GREETING_RETRY: Duration = Duration::from_millis(250);
const GREETINGS: u8 = 4;
const ACK_TIMEOUT: Duration = Duration::from_millis(400);
const KEEPALIVE: Duration = Duration::from_secs(1);
const SHOW_AT_LEAST_EVERY: Duration = Duration::from_millis(40);
const WINDOW: usize = 8 * 1024;
const LARGEST_MESSAGE: usize = 680;
const SMALLEST_UPDATE: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Greeting { since: Option<Instant>, tries: u8 },
    Streaming,
    Unsupported,
}

struct Flight {
    sequence: u16,
    bytes: usize,
    start: usize,
    pixels: Vec<u16>,
    sent: Instant,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub shown_frames: u64,
    pub bytes: u64,
    pub resyncs: u64,
    pub last_latency: Option<Duration>,
}

pub struct Stream {
    phase: Phase,
    model: Vec<Option<u16>>,
    confirmed: Vec<Option<u16>>,
    token: Option<u32>,
    acked: u16,
    flights: VecDeque<Flight>,
    capacity: usize,
    target: Option<Arc<[u16]>>,
    cursor: usize,
    last_sent: Option<Instant>,
    last_show: Option<Instant>,
    changed_at: Option<Instant>,
    awaiting_show: Option<(u16, Instant)>,
    stats: Stats,
}

impl Default for Stream {
    fn default() -> Self {
        Self {
            phase: Phase::Greeting {
                since: None,
                tries: 0,
            },
            model: vec![None; PIXELS],
            confirmed: vec![None; PIXELS],
            token: None,
            acked: 0,
            flights: VecDeque::new(),
            capacity: 0,
            target: None,
            cursor: 0,
            last_sent: None,
            last_show: None,
            changed_at: None,
            awaiting_show: None,
            stats: Stats::default(),
        }
    }
}

fn after(base: u16, sequence: u16) -> u16 {
    sequence.wrapping_sub(base) % SEQUENCES
}

impl Stream {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn reconnect(&mut self) {
        self.phase = Phase::Greeting {
            since: None,
            tries: 0,
        };
    }

    pub fn frame(&mut self, frame: Arc<[u16]>, now: Instant) {
        assert_eq!(frame.len(), PIXELS);
        if self.target.as_deref() == Some(&*frame) {
            return;
        }
        self.changed_at.get_or_insert(now);
        self.target = Some(frame);
    }

    pub fn receive(&mut self, reply: Reply, now: Instant) {
        match reply {
            Reply::Welcome {
                capacity,
                token,
                sequence,
            } => self.welcome(capacity, token, sequence, now),
            Reply::Ack { sequence, refused } => {
                if self.phase != Phase::Streaming {
                    return;
                }
                if refused {
                    self.resync();
                    return;
                }
                if self.flights.front().is_none_or(|f| f.sequence != sequence) {
                    return;
                }
                let flight = self.flights.pop_front().expect("front was checked");
                self.confirm(&flight);
                self.acked = flight.sequence;
            }
            Reply::Shown { sequence } => {
                if let Some((awaited, since)) = self.awaiting_show
                    && after(awaited, sequence) < SEQUENCES / 2
                {
                    self.awaiting_show = None;
                    self.stats.shown_frames += 1;
                    self.stats.last_latency = Some(now.duration_since(since));
                }
            }
            Reply::LegacyAck => {}
        }
    }

    pub fn poll(&mut self, now: Instant) -> Option<Vec<u8>> {
        match self.phase {
            Phase::Unsupported => None,
            Phase::Greeting { since, tries } => {
                if since.is_some_and(|since| now.duration_since(since) < GREETING_RETRY) {
                    return None;
                }
                if tries == GREETINGS {
                    self.phase = Phase::Unsupported;
                    return None;
                }
                self.phase = Phase::Greeting {
                    since: Some(now),
                    tries: tries + 1,
                };
                Some(wire::hello())
            }
            Phase::Streaming => self.stream(now),
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        match self.phase {
            Phase::Unsupported => None,
            Phase::Greeting { since, .. } => since.map(|since| since + GREETING_RETRY),
            Phase::Streaming => self
                .flights
                .front()
                .map(|f| f.sent + ACK_TIMEOUT)
                .or_else(|| self.last_sent.map(|sent| sent + KEEPALIVE)),
        }
    }

    fn welcome(&mut self, capacity: usize, token: u32, sequence: u16, now: Instant) {
        if self.token == Some(token) {
            let reached = after(self.acked, sequence);
            for flight in std::mem::take(&mut self.flights) {
                if after(self.acked, flight.sequence) <= reached {
                    self.confirm(&flight);
                }
            }
        } else {
            self.confirmed.fill(None);
        }
        self.flights.clear();
        self.model.clone_from(&self.confirmed);
        self.token = Some(token);
        self.acked = sequence;
        self.capacity = capacity.min(WINDOW);
        self.cursor = 0;
        self.awaiting_show = None;
        self.phase = Phase::Streaming;
        if self.target.is_some() {
            self.changed_at = Some(now);
        }
    }

    fn confirm(&mut self, flight: &Flight) {
        for (known, &pixel) in self.confirmed[flight.start..]
            .iter_mut()
            .zip(&flight.pixels)
        {
            *known = Some(pixel);
        }
    }

    fn resync(&mut self) {
        self.stats.resyncs += 1;
        self.token = None;
        self.flights.clear();
        self.reconnect();
    }

    fn in_flight(&self) -> usize {
        self.flights.iter().map(|f| f.bytes).sum()
    }

    fn stream(&mut self, now: Instant) -> Option<Vec<u8>> {
        if self
            .flights
            .front()
            .is_some_and(|f| now.duration_since(f.sent) >= ACK_TIMEOUT)
        {
            self.resync();
            return self.poll(now);
        }
        let room = self
            .capacity
            .saturating_sub(self.in_flight())
            .min(LARGEST_MESSAGE);
        let budget = (0..=LARGEST_MESSAGE)
            .rev()
            .step_by(16)
            .find(|&data| wire::wire_len(data) <= room)
            .unwrap_or(0);
        let target = self.target.clone()?;
        let start = codec::first_difference(&self.model, &target, self.cursor);
        let update = match start {
            Some(_) if budget < SMALLEST_UPDATE => return None,
            Some(start) => codec::encode(&mut self.model, &target, start, budget),
            None if self.flights.is_empty()
                && self
                    .last_sent
                    .is_none_or(|sent| now.duration_since(sent) >= KEEPALIVE) =>
            {
                codec::Update {
                    start: PIXELS,
                    end: PIXELS,
                    data: Vec::new(),
                }
            }
            None => return None,
        };
        let complete =
            start.is_some() && codec::first_difference(&self.model, &target, 0).is_none();
        let show = complete
            || (start.is_some()
                && self
                    .last_show
                    .is_none_or(|shown| now.duration_since(shown) >= SHOW_AT_LEAST_EVERY));
        let sequence = (self.acked + self.flights.len() as u16 + 1) % SEQUENCES;
        let message = wire::update(sequence, show, &update);
        if show {
            self.last_show = Some(now);
        }
        if complete && let Some(since) = self.changed_at.take() {
            self.awaiting_show = Some((sequence, since));
        }
        self.cursor = update.end % PIXELS;
        self.flights.push_back(Flight {
            sequence,
            bytes: message.len(),
            start: update.start,
            pixels: target[update.start..update.end].to_vec(),
            sent: now,
        });
        self.last_sent = Some(now);
        self.stats.bytes += message.len() as u64;
        Some(message)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::link::{codec::tests::scene, sim::Device, wire::read_update};

    fn run(stream: &mut Stream, device: &mut Device, now: Instant) -> usize {
        let mut sent = 0;
        for _ in 0..10_000 {
            let Some(message) = stream.poll(now) else {
                return sent;
            };
            sent += message.len();
            for reply in device.take(&message) {
                stream.receive(reply, now);
            }
        }
        panic!("stream never settled");
    }

    #[test]
    fn handshake_then_frames_reach_the_screen_and_report_latency() {
        let now = Instant::now();
        let (mut stream, mut device) = (Stream::default(), Device::new(5));
        stream.frame(scene(1).into(), now);
        run(&mut stream, &mut device, now);
        assert_eq!(device.shown, scene(1));
        stream.frame(scene(2).into(), now);
        run(&mut stream, &mut device, now);
        assert_eq!(device.shown, scene(2));
        assert_eq!(stream.stats().shown_frames, 2);
    }

    #[test]
    fn credit_window_bounds_bytes_in_flight() {
        let now = Instant::now();
        let (mut stream, mut device) = (Stream::default(), Device::new(5));
        let hello = stream.poll(now).unwrap();
        for reply in device.take(&hello) {
            stream.receive(reply, now);
        }
        stream.frame(scene(3).into(), now);
        let mut queued = Vec::new();
        while let Some(message) = stream.poll(now) {
            queued.push(message);
        }
        assert!(queued.iter().map(Vec::len).sum::<usize>() <= WINDOW);
        assert!(queued.iter().all(|m| m.len() <= LARGEST_MESSAGE));
        for message in queued {
            for reply in device.take(&message) {
                stream.receive(reply, now);
            }
        }
        run(&mut stream, &mut device, now);
        assert_eq!(device.shown, scene(3));
    }

    #[test]
    fn same_panel_after_reconnect_needs_no_repaint() {
        let now = Instant::now();
        let (mut stream, mut device) = (Stream::default(), Device::new(9));
        stream.frame(scene(4).into(), now);
        run(&mut stream, &mut device, now);
        stream.reconnect();
        assert!(run(&mut stream, &mut device, now) < 64);
        assert_eq!(device.shown, scene(4));
    }

    #[test]
    fn rebooted_panel_is_repainted_in_full() {
        let now = Instant::now();
        let (mut stream, mut device) = (Stream::default(), Device::new(9));
        stream.frame(scene(4).into(), now);
        run(&mut stream, &mut device, now);
        let mut rebooted = Device::new(10);
        stream.reconnect();
        run(&mut stream, &mut rebooted, now);
        assert_eq!(rebooted.shown, scene(4));
    }

    #[test]
    fn lost_update_times_out_resyncs_and_converges() {
        let start = Instant::now();
        let (mut stream, mut device) = (Stream::default(), Device::new(1));
        stream.frame(scene(5).into(), start);
        run(&mut stream, &mut device, start);
        stream.frame(scene(6).into(), start);
        device.drop_next = true;
        run(&mut stream, &mut device, start);
        run(&mut stream, &mut device, start + ACK_TIMEOUT);
        assert_eq!(device.shown, scene(6));
        assert_eq!(stream.stats().resyncs, 1);
    }

    #[test]
    fn silent_device_is_unsupported_after_a_few_greetings() {
        let mut now = Instant::now();
        let mut stream = Stream::default();
        let mut greetings = 0;
        while stream.phase() != Phase::Unsupported {
            greetings += usize::from(stream.poll(now).is_some());
            now += GREETING_RETRY;
        }
        assert_eq!(greetings, usize::from(GREETINGS));
    }

    #[test]
    fn idle_stream_sends_a_keepalive_each_second() {
        let now = Instant::now();
        let (mut stream, mut device) = (Stream::default(), Device::new(1));
        stream.frame(scene(1).into(), now);
        run(&mut stream, &mut device, now);
        assert!(stream.poll(now + Duration::from_millis(500)).is_none());
        let keepalive = stream.poll(now + KEEPALIVE).unwrap();
        assert_eq!(read_update(&keepalive).unwrap().2.data, Vec::<u8>::new());
    }
}
