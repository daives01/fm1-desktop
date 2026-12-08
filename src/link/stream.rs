use super::{
    codec::{self, PIXELS},
    wire::{self, Counters, Reply, SEQUENCES},
};
use crate::firmware::Leds;
use std::{collections::VecDeque, sync::Arc, time::Duration};
use web_time::Instant;

pub(super) const GREETING_RETRY: Duration = Duration::from_millis(250);
pub(super) const GREETINGS: u8 = 4;
const REGREET: Duration = Duration::from_secs(1);
const ACK_TIMEOUT: Duration = Duration::from_millis(400);
const KEEPALIVE: Duration = Duration::from_secs(1);
const SHOW_PARTIAL_AFTER: Duration = Duration::from_millis(100);
const WINDOW: usize = 8 * 1024;
const LARGEST_MESSAGE: usize = 680;
const SMALLEST_UPDATE: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Greeting { since: Option<Instant>, tries: u8 },
    Streaming { capacity: usize },
    Unsupported,
}

#[derive(Clone, Copy)]
struct Panel {
    token: u32,
    version: u8,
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
    pub receiver: Option<Counters>,
}

pub struct Stream {
    phase: Phase,
    panel: Option<Panel>,
    model: Vec<Option<u16>>,
    confirmed: Vec<Option<u16>>,
    acked: u16,
    flights: VecDeque<Flight>,
    target: Option<Arc<[u16]>>,
    next: Option<(Arc<[u16]>, Instant)>,
    cursor: usize,
    begun: Option<Instant>,
    last_sent: Option<Instant>,
    last_show: Option<Instant>,
    changed_at: Option<Instant>,
    awaiting_show: VecDeque<(u16, Instant)>,
    leds: Option<Leds>,
    leds_shown: Option<Leds>,
    stats: Stats,
}

impl Default for Stream {
    fn default() -> Self {
        Self {
            phase: Phase::Greeting {
                since: None,
                tries: 0,
            },
            panel: None,
            model: vec![None; PIXELS],
            confirmed: vec![None; PIXELS],
            acked: 0,
            flights: VecDeque::new(),
            target: None,
            next: None,
            cursor: 0,
            begun: None,
            last_sent: None,
            last_show: None,
            changed_at: None,
            awaiting_show: VecDeque::new(),
            leds: None,
            leds_shown: None,
            stats: Stats::default(),
        }
    }
}

fn after(base: u16, sequence: u16) -> u16 {
    sequence.wrapping_sub(base) % SEQUENCES
}

impl Stream {
    pub fn streaming(&self) -> bool {
        matches!(self.phase, Phase::Streaming { .. })
    }

    pub fn unsupported(&self) -> bool {
        self.phase == Phase::Unsupported
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn version(&self) -> Option<u8> {
        self.panel.map(|panel| panel.version)
    }

    pub fn reconnect(&mut self) {
        self.phase = Phase::Greeting {
            since: None,
            tries: 0,
        };
    }

    pub fn frame(&mut self, frame: Arc<[u16]>, now: Instant) {
        assert_eq!(frame.len(), PIXELS);
        let since = match &self.next {
            Some((next, _)) if **next == *frame => return,
            Some((_, since)) => *since,
            None if self.target.as_deref() == Some(&*frame) => return,
            None => now,
        };
        self.next = Some((frame, since));
    }

    pub fn leds(&mut self, leds: Leds) {
        self.leds = Some(leds);
    }

    pub fn receive(&mut self, reply: Reply, now: Instant) {
        match reply {
            Reply::Welcome {
                version,
                capacity,
                token,
                sequence,
            } => self.welcome(Panel { token, version }, capacity, sequence, now),
            Reply::Ack { sequence, refused } => {
                if !self.streaming() {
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
                let mut newest = None;
                while let Some(&(awaited, since)) = self.awaiting_show.front()
                    && after(awaited, sequence) < SEQUENCES / 2
                {
                    self.awaiting_show.pop_front();
                    newest = Some(since);
                }
                if let Some(since) = newest {
                    self.stats.shown_frames += 1;
                    self.stats.last_latency = Some(now.duration_since(since));
                }
            }
            Reply::Stats(counters) => self.stats.receiver = Some(counters),
            Reply::LegacyAck => {}
        }
    }

    pub fn poll(&mut self, now: Instant) -> Option<Vec<u8>> {
        match self.phase {
            Phase::Unsupported => None,
            Phase::Greeting { since, tries } => {
                if since.is_some_and(|since| now.duration_since(since) < self.greeting_retry(tries))
                {
                    return None;
                }
                if tries == GREETINGS && self.panel.is_none() {
                    self.phase = Phase::Unsupported;
                    return None;
                }
                self.phase = Phase::Greeting {
                    since: Some(now),
                    tries: (tries + 1).min(GREETINGS),
                };
                Some(wire::hello())
            }
            Phase::Streaming { capacity } => self.stream(capacity, now),
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        match self.phase {
            Phase::Unsupported => None,
            Phase::Greeting { since, tries } => {
                since.map(|since| since + self.greeting_retry(tries))
            }
            Phase::Streaming { .. } => self
                .flights
                .front()
                .map(|f| f.sent + ACK_TIMEOUT)
                .or_else(|| self.last_sent.map(|sent| sent + KEEPALIVE)),
        }
    }

    fn greeting_retry(&self, tries: u8) -> Duration {
        if tries == GREETINGS {
            REGREET
        } else {
            GREETING_RETRY
        }
    }

    fn welcome(&mut self, panel: Panel, capacity: usize, sequence: u16, now: Instant) {
        if self.panel.is_some_and(|known| known.token == panel.token) {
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
        self.panel = Some(panel);
        self.leds_shown = None;
        self.acked = sequence;
        self.awaiting_show.clear();
        self.phase = Phase::Streaming {
            capacity: capacity.min(WINDOW),
        };
        self.adopt();
        if self.target.is_some() {
            self.changed_at = Some(now);
        }
    }

    fn adopt(&mut self) {
        if let Some((frame, since)) = self.next.take() {
            self.target = Some(frame);
            self.changed_at = Some(since);
        }
        self.cursor = 0;
        self.begun = None;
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
        self.reconnect();
    }

    fn in_flight(&self) -> usize {
        self.flights.iter().map(|f| f.bytes).sum()
    }

    fn stream(&mut self, capacity: usize, now: Instant) -> Option<Vec<u8>> {
        if self
            .flights
            .front()
            .is_some_and(|f| now.duration_since(f.sent) >= ACK_TIMEOUT)
        {
            self.resync();
            return self.poll(now);
        }
        if self.version().is_some_and(|v| v >= wire::LEDS_FROM_VERSION)
            && self.leds != self.leds_shown
            && let Some(leds) = self.leds
        {
            self.leds_shown = Some(leds);
            return Some(wire::leds(&leds));
        }
        let room = capacity
            .saturating_sub(self.in_flight())
            .min(LARGEST_MESSAGE);
        let budget = (0..=LARGEST_MESSAGE)
            .rev()
            .step_by(16)
            .find(|&data| wire::wire_len(data) <= room)
            .unwrap_or(0);
        if self.next.is_some()
            && self
                .target
                .as_ref()
                .is_none_or(|target| codec::first_difference(&self.model, target, 0).is_none())
        {
            self.adopt();
        }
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
        if start.is_some() {
            self.begun.get_or_insert(now);
        }
        let overdue = |since: Instant| now.duration_since(since) >= SHOW_PARTIAL_AFTER;
        let show =
            complete || (self.begun.is_some_and(overdue) && self.last_show.is_none_or(overdue));
        let sequence = (self.acked + self.flights.len() as u16 + 1) % SEQUENCES;
        let message = wire::update(sequence, show, &update);
        if show {
            self.last_show = Some(now);
        }
        if complete {
            self.begun = None;
            if let Some(since) = self.changed_at.take() {
                self.awaiting_show.push_back((sequence, since));
            }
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
    use crate::{
        firmware::{LINES, Led},
        link::{codec::tests::scene, sim::Device, wire::read_update},
    };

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
    fn frames_arriving_mid_send_reach_the_screen_only_whole() {
        let mut now = Instant::now();
        let (mut stream, mut device) = (Stream::default(), Device::new(5));
        let frames: Vec<Arc<[u16]>> = (10..16).map(|seed| scene(seed).into()).collect();
        let (mut submitted, mut shows) = (0, 0);
        for step in 0..10_000 {
            now += Duration::from_millis(4);
            if step % 3 == 0 && submitted < frames.len() {
                stream.frame(frames[submitted].clone(), now);
                submitted += 1;
            }
            let Some(message) = stream.poll(now) else {
                if submitted == frames.len() {
                    break;
                }
                continue;
            };
            for reply in device.take(&message) {
                if let Reply::Shown { .. } = reply {
                    assert!(frames.iter().any(|frame| **frame == *device.shown));
                    shows += 1;
                }
                stream.receive(reply, now);
            }
        }
        assert_eq!(device.shown, *frames[frames.len() - 1]);
        assert!((2..frames.len()).contains(&shows));
    }

    #[test]
    fn shown_replies_behind_the_stream_still_count_their_frames() {
        let now = Instant::now();
        let (mut stream, mut device) = (Stream::default(), Device::new(3));
        stream.frame(scene(1).into(), now);
        run(&mut stream, &mut device, now);
        let mut late = Vec::new();
        for seed in [2, 3] {
            stream.frame(scene(seed).into(), now);
            while let Some(message) = stream.poll(now) {
                for reply in device.take(&message) {
                    match reply {
                        Reply::Shown { .. } => late.push(reply),
                        reply => stream.receive(reply, now),
                    }
                }
            }
        }
        for reply in late {
            stream.receive(reply, now);
        }
        assert_eq!(stream.stats().shown_frames, 3);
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
    fn lights_reach_the_panel_once_a_change_and_again_after_a_reboot() {
        let now = Instant::now();
        let (mut stream, mut device) = (Stream::default(), Device::new(9));
        let mut leds = [Led::Off; LINES];
        leds[8] = Led::Lit;
        leds[14] = Led::Glow;
        stream.frame(scene(1).into(), now);
        stream.leds(leds);
        run(&mut stream, &mut device, now);
        stream.leds(leds);
        run(&mut stream, &mut device, now);
        assert_eq!((device.leds, device.light_messages), (Some(leds), 1));
        leds[8] = Led::Off;
        stream.leds(leds);
        run(&mut stream, &mut device, now);
        assert_eq!((device.leds, device.light_messages), (Some(leds), 2));
        let mut rebooted = Device::new(10);
        stream.reconnect();
        run(&mut stream, &mut rebooted, now);
        assert_eq!(rebooted.leds, Some(leds));
        let mut older = Device::new(11);
        older.version = 2;
        stream.reconnect();
        run(&mut stream, &mut older, now);
        assert_eq!(older.shown, scene(1));
        assert_eq!(older.light_messages, 0, "a version 2 panel gets none");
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
    fn a_panel_that_spoke_frames_keeps_frames_through_a_long_silence() {
        let start = Instant::now();
        let (mut stream, mut device) = (Stream::default(), Device::new(1));
        stream.frame(scene(5).into(), start);
        run(&mut stream, &mut device, start);
        stream.frame(scene(6).into(), start);
        let mut now = start;
        for _ in 0..40 {
            while stream.poll(now).is_some() {}
            now += GREETING_RETRY;
        }
        assert!(!stream.unsupported());
        run(&mut stream, &mut device, now + REGREET);
        assert!(stream.streaming());
        assert_eq!(device.shown, scene(6));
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
