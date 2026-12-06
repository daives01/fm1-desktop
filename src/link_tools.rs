use crate::{
    catalog,
    cli::{ms, play},
    firmware::{BLOCK, Firmware},
    link::{
        Frame, PIXELS, SIDE, codec, legacy,
        sim::Device,
        stream::Stream,
        wire::{self, Reply},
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

fn firmware_frames(path: &Path, count: usize) -> Result<Vec<Frame>> {
    let bytes = catalog::bytes(path)?;
    let mut fw = Firmware::boot(&bytes, Path::new(""), 48_000)?;
    play(&mut fw)?;
    let mut audio = [[0.; 2]; BLOCK];
    let mut frames: Vec<Frame> = Vec::new();
    let mut has_link_screen = false;
    for _ in 0..count * 8 {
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
        if frames.last() != Some(&frame) {
            frames.push(frame);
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

fn workload(args: &[String]) -> Result<Vec<Frame>> {
    match args {
        [] => Ok((0..120).map(|i| waveform(f64::from(i) * 0.12)).collect()),
        [path] => firmware_frames(Path::new(path), 120),
        _ => bail!("Expected at most one firmware file"),
    }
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
    let mut at = 1300;
    let mut exchange = |stream: &mut Stream, at: u64, schedule: &mut Vec<String>| {
        while let Some(message) = stream.poll(now) {
            schedule.push(format!("{at}:{}", hex(&message)));
            for reply in device.take(&message) {
                stream.receive(reply, now);
            }
        }
    };
    exchange(&mut stream, at, &mut schedule);
    for frame in &frames {
        at += if marks.is_empty() { 200 } else { 120 };
        stream.frame(frame.clone(), now);
        exchange(&mut stream, at, &mut schedule);
        marks.push(at.to_string());
    }
    std::fs::write(dir.join("usb.txt"), schedule.join(";"))?;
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
}

impl Probe {
    fn connect() -> Result<(Self, midir::MidiInputConnection<()>)> {
        let is_link = crate::midi::is_link;
        let mut input = MidiInput::new("FM-1 link-check")?;
        input.ignore(Ignore::None);
        let in_port = input
            .ports()
            .into_iter()
            .find(|p| input.port_name(p).is_ok_and(|n| is_link(&n)))
            .context("No VIBE FM Link MIDI input")?;
        let output = MidiOutput::new("FM-1 link-check")?;
        let out_port = output
            .ports()
            .into_iter()
            .find(|p| output.port_name(p).is_ok_and(|n| is_link(&n)))
            .context("No VIBE FM Link MIDI output")?;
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
                self.stream.receive(reply, Instant::now());
                while let Ok(reply) = self.replies.try_recv() {
                    self.stream.receive(reply, Instant::now());
                }
            }
        }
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

pub fn check(args: &[String]) -> Result<()> {
    let (lcd_clock, rest) = match args {
        [flag, divider, rest @ ..] if flag == "--lcd-clock" => (Some(divider.parse::<u8>()?), rest),
        rest => (None, rest),
    };
    let frames = workload(rest)?;
    let (mut probe, _listening) = Probe::connect()?;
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
    let start_bytes = probe.sent;
    let start = Instant::now();
    for frame in frames.iter().cycle().take(frames.len().max(120)) {
        moving.push(probe.show(frame.clone(), Duration::from_secs(2))?);
    }
    let elapsed = start.elapsed();
    summary("Animation", moving.clone());
    println!(
        "Animation: {:.1} frames/s, {:.0} KB/s over USB, {} resyncs",
        moving.len() as f64 / elapsed.as_secs_f64(),
        (probe.sent - start_bytes) as f64 / elapsed.as_secs_f64() / 1000.,
        probe.stream.stats().resyncs
    );
    probe.show(black, Duration::from_secs(5))?;
    Ok(())
}
