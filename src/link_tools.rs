#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "command-line output"
)]

use crate::{
    catalog,
    cli::{ms, play},
    firmware::{BLOCK, Firmware, Host},
    link::{
        Frame, PIXELS, SIDE, codec, legacy,
        sim::Device,
        stream::Stream,
        wire::{self, Counters, Reply},
    },
    session::letterbox,
};
use anyhow::{Context, Result, bail, ensure};
use midir::{Ignore, MidiInput, MidiOutput};
use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

const DRAW: Duration = Duration::from_micros(16_667);

type Timeline = Vec<(u32, Frame)>;

fn firmware_frames(path: &Path, count: usize) -> Result<Timeline> {
    let bytes = catalog::bytes(path)?;
    let mut fw = Firmware::boot(&bytes, Host::detached(), 48_000)?;
    play(&mut fw)?;
    let mut audio = [[0.; 2]; BLOCK];
    let mut frames: Timeline = Vec::new();
    let mut has_link_screen = false;
    for draw in 0..count as u32 * 8 {
        for _ in 0..6 {
            fw.audio(&mut audio)?;
        }
        let picture = fw.picture()?;
        has_link_screen |= picture.link.is_some();
        let Some(frame) = picture
            .link
            .map(Frame::from)
            .or_else(|| (!has_link_screen).then(|| letterbox(&picture.screen)))
        else {
            continue;
        };
        if frames.last().is_none_or(|(_, last)| *last != frame) {
            frames.push((draw, frame));
        }
        if frames.len() == count {
            break;
        }
    }
    ensure!(!frames.is_empty(), "{} drew nothing", path.display());
    Ok(frames)
}

fn waveform(phase: f64) -> Frame {
    let mut frame = vec![0x0841u16; PIXELS];
    let height = |x: usize| (120. + (x as f64 * 0.055 + phase).sin() * 60.) as usize;
    for x in 1..SIDE {
        let (a, b) = (height(x - 1), height(x));
        for y in a.min(b)..=a.max(b) {
            frame[y * SIDE + x] = 0x07e0;
        }
    }
    frame.into()
}

fn test_card() -> Frame {
    (0..PIXELS)
        .map(|i| {
            let (x, y) = (i % SIDE, i / SIDE);
            match (x / 30 + y / 30) % 4 {
                0 => ((x * 31 / SIDE) << 11 | (y * 63 / SIDE) << 5) as u16,
                1 => 0xffff,
                2 if (x ^ y) & 4 == 0 => 0xf800,
                _ => 0x001f,
            }
        })
        .collect()
}

fn timeline(args: &[String]) -> Result<Timeline> {
    match args {
        [] => Ok((0..120)
            .map(|i| (i, waveform(f64::from(i) * 0.12)))
            .collect()),
        [path] => firmware_frames(Path::new(path), 120),
        _ => bail!("Expected at most one firmware file"),
    }
}

fn workload(args: &[String]) -> Result<Vec<Frame>> {
    Ok(timeline(args)?
        .into_iter()
        .map(|(_, frame)| frame)
        .collect())
}

fn legacy_cost(before: &[u16], after: &[u16]) -> (usize, usize) {
    let now = Instant::now();
    let mut sender = legacy::Sender::new(now);
    while let Some(packet) = sender.next(before, now) {
        assert!(!packet.is_empty());
        sender.acknowledge(now);
        if packet.len() == 9 {
            break;
        }
    }
    sender.update(Some(before), after);
    let (mut packets, mut bytes) = (0, 0);
    while let Some(packet) = sender.next(after, now) {
        if packet.len() == 9 && packet[5..8] == [0, 0, 0] {
            break;
        }
        packets += 1;
        bytes += packet.len();
        sender.acknowledge(now);
    }
    (packets, bytes)
}

fn frames_cost(before: &[u16], after: &[u16]) -> (usize, usize) {
    let mut model: Vec<_> = before.iter().copied().map(Some).collect();
    let (mut messages, mut bytes, mut cursor) = (0, 0, 0);
    while let Some(start) = codec::first_difference(&model, after, cursor) {
        let update = codec::encode(&mut model, after, start, 1536);
        messages += 1;
        bytes += wire::wire_len(update.data.len());
        cursor = update.end % PIXELS;
    }
    (messages, bytes)
}

pub fn bench(args: &[String]) -> Result<()> {
    let frames = workload(args)?;
    let black = vec![0u16; PIXELS];
    let mut rows = vec![("first frame", &black[..], &frames[0][..])];
    rows.extend(
        frames
            .windows(2)
            .map(|pair| ("next frame", &pair[0][..], &pair[1][..])),
    );
    let card = test_card();
    rows.push(("test card", &black[..], &card[..]));
    let (mut legacy_total, mut frames_total) = (0, 0);
    println!(
        "{:<12} {:>9} {:>9} {:>9} {:>9}",
        "", "stock pk", "stock B", "frames pk", "frames B"
    );
    for (i, (name, before, after)) in rows.iter().enumerate() {
        let (lp, lb) = legacy_cost(before, after);
        let (fp, fb) = frames_cost(before, after);
        legacy_total += lb;
        frames_total += fb;
        if i < 3 || i + 1 == rows.len() {
            println!("{name:<12} {lp:>9} {lb:>9} {fp:>9} {fb:>9}");
        }
    }
    println!(
        "{} transitions: stock {} B, frames {} B ({:.1}x smaller)",
        rows.len(),
        legacy_total,
        frames_total,
        legacy_total as f64 / frames_total.max(1) as f64
    );
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

pub fn trace(args: &[String]) -> Result<()> {
    let (dir, rest) = args
        .split_first()
        .context("Usage: fm1-desktop link-trace DIR [FIRMWARE.wasm]")?;
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir)?;
    let mut frames = workload(rest)?;
    frames.truncate(24);
    frames.insert(0, test_card());
    let now = Instant::now();
    let mut stream = Stream::default();
    let mut device = Device::new(1);
    let (mut schedule, mut marks) = (Vec::new(), Vec::new());
    let mut at = 2000;
    let mut exchange = |stream: &mut Stream, at: u64, schedule: &mut Vec<String>| {
        while let Some(message) = stream.poll(now) {
            schedule.push(format!("{at}:{}", hex(&message)));
            for reply in device.take(&message) {
                stream.receive(reply, now);
            }
        }
    };
    exchange(&mut stream, at, &mut schedule);
    schedule.push(format!("{}:{}", at + 100, hex(&wire::stats())));
    for frame in &frames {
        at += if marks.is_empty() { 200 } else { 120 };
        stream.frame(frame.clone(), now);
        exchange(&mut stream, at, &mut schedule);
        marks.push(at.to_string());
    }
    schedule.push(format!("{}:{}", at + 300, hex(&wire::stats())));
    std::fs::write(dir.join("usb.txt"), schedule.join(";"))?;
    let c = device.counters;
    eprintln!(
        "Simulated receiver: {} presents, {} windows, {} transfers, {} px",
        c.presents, c.windows, c.transfers, c.pixels
    );
    std::fs::write(dir.join("frames.txt"), marks.join("\n"))?;
    let last = frames.last().expect("at least the test card");
    std::fs::write(
        dir.join("expected.rgb565"),
        last.iter()
            .flat_map(|p| p.to_le_bytes())
            .collect::<Vec<_>>(),
    )?;
    println!("{}", at + 400);
    Ok(())
}

struct Probe {
    stream: Stream,
    output: midir::MidiOutputConnection,
    replies: Receiver<Reply>,
    sent: usize,
    last: Option<Frame>,
    latencies: Vec<Duration>,
}

impl Probe {
    fn connect(port: Option<&str>) -> Result<(Self, midir::MidiInputConnection<()>)> {
        let is_link =
            |name: &str| crate::midi::is_link(name) && port.is_none_or(|port| name.contains(port));
        let mut input = MidiInput::new("FM-1 link-check")?;
        input.ignore(Ignore::None);
        let in_port = input
            .ports()
            .into_iter()
            .find(|p| input.port_name(p).is_ok_and(|n| is_link(&n)))
            .context("No FM-1 Desktop Connector or Link MIDI input")?;
        let output = MidiOutput::new("FM-1 link-check")?;
        let out_port = output
            .ports()
            .into_iter()
            .find(|p| output.port_name(p).is_ok_and(|n| is_link(&n)))
            .context("No FM-1 Desktop Connector or Link MIDI output")?;
        let (tx, replies) = channel();
        let listening = input
            .connect(
                &in_port,
                "link-check",
                move |_, bytes, _| {
                    if let Some(reply) = wire::parse(bytes) {
                        let _ = tx.send(reply);
                    }
                },
                (),
            )
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let output = output
            .connect(&out_port, "link-check")
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok((
            Self {
                stream: Stream::default(),
                output,
                replies,
                sent: 0,
                last: None,
                latencies: Vec::new(),
            },
            listening,
        ))
    }

    fn send(&mut self, message: &[u8]) -> Result<()> {
        self.sent += message.len();
        self.output
            .send(message)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }

    fn pump(&mut self, until: Instant) -> Result<()> {
        loop {
            let now = Instant::now();
            while let Some(message) = self.stream.poll(now) {
                self.send(&message)?;
            }
            if now >= until {
                return Ok(());
            }
            let wake = self.stream.deadline().map_or(until, |d| d.min(until));
            if let Ok(reply) = self
                .replies
                .recv_timeout(wake.saturating_duration_since(now))
            {
                self.receive(reply);
                while let Ok(reply) = self.replies.try_recv() {
                    self.receive(reply);
                }
            }
        }
    }

    fn receive(&mut self, reply: Reply) {
        let shown = self.stream.stats().shown_frames;
        self.stream.receive(reply, Instant::now());
        let stats = self.stream.stats();
        if stats.shown_frames != shown
            && let Some(latency) = stats.last_latency
        {
            self.latencies.push(latency);
        }
    }

    fn counters(&mut self) -> Result<Option<Counters>> {
        if self.stream.version() < 2 {
            return Ok(None);
        }
        let before = self.stream.stats().receiver;
        self.send(&wire::stats())?;
        let deadline = Instant::now() + Duration::from_millis(500);
        while self.stream.stats().receiver == before {
            ensure!(Instant::now() < deadline, "The receiver sent no counters");
            self.pump(Instant::now() + Duration::from_millis(2))?;
        }
        Ok(self.stream.stats().receiver)
    }

    fn live(&mut self, timeline: &[(u32, Frame)]) -> Result<()> {
        let draws = timeline.last().map_or(1, |(draw, _)| draw + 1);
        let laps = (360 / draws).max(1);
        let counters = self.counters()?;
        let (bytes, shown, resyncs) = {
            let stats = self.stream.stats();
            (self.sent, stats.shown_frames, stats.resyncs)
        };
        self.latencies.clear();
        let start = Instant::now();
        for lap in 0..laps {
            for (draw, frame) in timeline {
                self.pump(start + DRAW * (lap * draws + draw))?;
                self.stream.frame(frame.clone(), Instant::now());
            }
        }
        self.pump(start + DRAW * laps * draws)?;
        let elapsed = start.elapsed().as_secs_f64();
        let stats = self.stream.stats();
        println!(
            "Live: firmware {:.1} frames/s, panel {:.1} frames/s, {:.0} KB/s over USB, {} resyncs",
            (timeline.len() as u32 * laps) as f64 / elapsed,
            (stats.shown_frames - shown) as f64 / elapsed,
            (self.sent - bytes) as f64 / elapsed / 1000.,
            stats.resyncs - resyncs
        );
        let latencies = std::mem::take(&mut self.latencies);
        ensure!(!latencies.is_empty(), "No live frame was shown");
        summary("Live frame to panel", latencies);
        receiver_report("Live", counters, self.counters()?);
        self.last = None;
        Ok(())
    }

    fn show(&mut self, frame: Frame, timeout: Duration) -> Result<Duration> {
        if self.last.as_ref() == Some(&frame) {
            return Ok(Duration::ZERO);
        }
        self.last = Some(frame.clone());
        let shown = self.stream.stats().shown_frames;
        self.stream.frame(frame, Instant::now());
        let deadline = Instant::now() + timeout;
        while self.stream.stats().shown_frames == shown {
            ensure!(Instant::now() < deadline, "The frame was never shown");
            self.pump(Instant::now() + Duration::from_millis(2))?;
        }
        self.stream
            .stats()
            .last_latency
            .context("Shown without a latency")
    }
}

fn summary(name: &str, mut samples: Vec<Duration>) {
    samples.sort();
    let at = |q: usize| ms(samples[(samples.len() - 1) * q / 100]);
    println!(
        "{name}: {} frames, median {:.1} ms, p95 {:.1} ms, worst {:.1} ms",
        samples.len(),
        at(50),
        at(95),
        at(100)
    );
}

fn receiver_report(name: &str, before: Option<Counters>, after: Option<Counters>) {
    let (Some(before), Some(after)) = (before, after) else {
        return;
    };
    let c = after.since(&before);
    let per = |n: u32| f64::from(n) / f64::from(c.presents.max(1));
    let share = |us: u32| f64::from(us) / 10. / f64::from(c.clock_ms.max(1));
    println!(
        "{name} receiver: {} presents of {:.1} ms ({:.0} windows, {:.0} transfers, {:.0} px), \
         LCD {:.0}% busy, decoding {:.0}%, USB held by a full ring {:.0}% ({} updates, {:.0} KB/s)",
        c.presents,
        per(c.present_us) / 1000.,
        per(c.windows),
        per(c.transfers),
        per(c.pixels),
        share(c.present_us),
        share(c.decode_us),
        f64::from(c.held_polls) * 10. / f64::from(c.clock_ms.max(1)),
        c.updates,
        f64::from(c.bytes) / f64::from(c.clock_ms.max(1)),
    );
}

pub fn check(args: &[String]) -> Result<()> {
    let (mut lcd_clock, mut port, mut rest) = (None, None, args);
    loop {
        match rest {
            [flag, divider, more @ ..] if flag == "--lcd-clock" => {
                lcd_clock = Some(divider.parse::<u8>()?);
                rest = more;
            }
            [flag, name, more @ ..] if flag == "--port" => {
                port = Some(name.as_str());
                rest = more;
            }
            _ => break,
        }
    }
    let timeline = timeline(rest)?;
    let frames: Vec<Frame> = timeline.iter().map(|(_, frame)| frame.clone()).collect();
    let (mut probe, _listening) = Probe::connect(port)?;
    let began = Instant::now();
    probe.pump(began + Duration::from_millis(5))?;
    while probe.stream.phase() != crate::link::stream::Phase::Streaming {
        ensure!(
            probe.stream.phase() != crate::link::stream::Phase::Unsupported,
            "The FM-1 is running Link without the frames protocol"
        );
        probe.pump(Instant::now() + Duration::from_millis(5))?;
    }
    println!("Handshake {:.1} ms", ms(began.elapsed()));
    if let Some(divider) = lcd_clock {
        probe.send(&wire::lcd_clock(divider))?;
        println!("LCD clock divider {divider}");
    }
    let black: Frame = vec![0u16; PIXELS].into();
    probe.show(black.clone(), Duration::from_secs(5))?;
    let card = probe.show(test_card(), Duration::from_secs(5))?;
    println!("Full-screen test card shown in {:.1} ms", ms(card));
    let mut small = Vec::new();
    for i in 0..30 {
        let mut frame = test_card().to_vec();
        let color = if i % 2 == 0 { 0xffe0 } else { 0x07ff };
        for y in 100..116 {
            frame[y * SIDE + 100..y * SIDE + 116].fill(color);
        }
        small.push(probe.show(frame.into(), Duration::from_secs(2))?);
    }
    summary("16 x 16 change", small);
    let mut moving = Vec::new();
    let counters = probe.counters()?;
    let start_bytes = probe.sent;
    let start = Instant::now();
    for frame in frames.iter().cycle().take(frames.len().max(120)) {
        moving.push(probe.show(frame.clone(), Duration::from_secs(2))?);
    }
    let elapsed = start.elapsed();
    summary("Animation, one frame at a time", moving.clone());
    println!(
        "Animation: {:.1} frames/s, {:.0} KB/s over USB, {} resyncs",
        moving.len() as f64 / elapsed.as_secs_f64(),
        (probe.sent - start_bytes) as f64 / elapsed.as_secs_f64() / 1000.,
        probe.stream.stats().resyncs
    );
    receiver_report("Animation", counters, probe.counters()?);
    probe.live(&timeline)?;
    probe.show(black, Duration::from_secs(5))?;
    Ok(())
}
