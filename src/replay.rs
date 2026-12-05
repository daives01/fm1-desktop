use crate::{
    catalog,
    firmware::{BLOCK, Event, Firmware},
    mirror::{self, PIXELS, SIDE, Sender},
    session::Session,
};
use anyhow::{Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering::Relaxed,
    thread,
    time::{Duration, Instant},
};

pub fn dispatch(args: &[String]) -> Option<Result<()>> {
    match args.first()?.as_str() {
        "probe" => Some(probe(&args[1..])),
        "mirror-bench" => Some(bench()),
        "mirror-trace" => Some(trace(&args[1..])),
        "replay" => Some(if args.len() > 1 {
            replay(args[1..].iter().map(PathBuf::from).collect())
        } else {
            Err(anyhow::anyhow!(
                "replay requires two or more firmware files"
            ))
        }),
        "audio-check" => Some(live(&args[1..])),
        "import" => Some(args[1..].iter().try_for_each(|path| {
            println!("{}", catalog::import(Path::new(path))?.display());
            Ok(())
        })),
        "raw" => Some(raw(&args[1..])),
        _ => None,
    }
}
fn probe(args: &[String]) -> Result<()> {
    ensure!(args.len() == 1, "Usage: fm1-desktop probe FILE.wasm");
    let bytes = catalog::bytes(Path::new(&args[0]))?;
    let mut fw = Firmware::boot(&bytes, Path::new(""), 48000)?;
    let picture = fw.picture()?;
    let mut audio = [[0.; 2]; BLOCK];
    fw.audio(&mut audio)?;
    ensure!(
        !picture.screen.is_empty(),
        "Firmware returned an empty display"
    );
    println!("OK {}", args[0]);
    Ok(())
}

fn raw(args: &[String]) -> Result<()> {
    ensure!(
        args.len() == 2,
        "Usage: fm1-desktop raw /path/to/fm1-live FILE.fwsc"
    );
    let package = Path::new(&args[1]).canonicalize()?;
    ensure!(
        package.is_file()
            && package
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("fwsc")),
        "Expected a local .fwsc package"
    );
    let bytes = std::fs::read(&package)?;
    let save = catalog::state(&bytes);
    std::fs::create_dir_all(&save)?;
    let status = std::process::Command::new(Path::new(&args[0]).canonicalize()?)
        .arg("--fwsc")
        .arg(package)
        .arg("--flash")
        .arg(save.join("flash.bin"))
        .status()?;
    ensure!(status.success(), "fm1-live exited with {status}");
    Ok(())
}
fn play(fw: &mut Firmware) -> Result<()> {
    fw.event(Event(1, 0, 1, 0.8, 0))?;
    fw.event(Event(1, 0, 0, 0., 0))?;
    fw.event(Event(3, 23, 1, 0., 0))?;
    fw.event(Event(3, 23, 0, 0., 0))?;
    fw.event(Event(2, 12, 1, 0.85, 0))?;
    fw.event(Event(4, 0, 0, 3., 0))?;
    Ok(())
}
fn replay(paths: Vec<PathBuf>) -> Result<()> {
    ensure!(paths.len() >= 2, "Provide two or more firmware files");
    for path in &paths {
        let start = Instant::now();
        let bytes = catalog::bytes(path)?;
        let mut fw = Firmware::boot(&bytes, Path::new(""), 48000)?;
        let before = fw.picture()?.screen;
        let boot = start.elapsed();
        play(&mut fw)?;
        let mut audio = [[0.; 2]; BLOCK];
        let mut peak = 0_f32;
        let mut longest = Duration::ZERO;
        let mut first = None;
        let mut durations = Vec::new();
        let process = Instant::now();
        for i in 0..375 {
            let at = Instant::now();
            fw.audio(&mut audio)?;
            let time = at.elapsed();
            longest = longest.max(time);
            durations.push(time);
            for sample in audio.iter().flatten() {
                peak = peak.max(sample.abs());
            }
            if i % 12 == 0 {
                let pic = fw.picture()?;
                if first.is_none() && pic.screen != before {
                    first = Some(i as f64 * BLOCK as f64 / 48.);
                }
            }
            if i == 187 {
                fw.event(Event(2, 12, 0, 0., 0))?;
            }
        }
        fw.save()?;
        durations.sort();
        let p95 = durations[durations.len() * 95 / 100];
        println!(
            "{}: boot+frame {:.2} ms, audio peak {:.4}, block p95 {:.3} ms max {:.3} ms, first changed frame {:?} ms (firmware timeline), {:.2} ms compute per second",
            path.display(),
            ms(boot),
            peak,
            ms(p95),
            ms(longest),
            first,
            ms(process.elapsed())
        );
        ensure!(
            peak > 0.0001,
            "Firmware produced silence for the scripted controls"
        );
        ensure!(first.is_some(), "Firmware never changed its display");
    }
    Ok(())
}
fn live(paths: &[String]) -> Result<()> {
    ensure!(paths.len() >= 2, "Provide two or more firmware files");
    for path in paths {
        let start = Instant::now();
        let s = Session::start(path.into(), false, None, || {});
        while s.rendered.load(Relaxed) == 0 && start.elapsed() < Duration::from_secs(45) {
            thread::sleep(Duration::from_millis(5));
        }
        ensure!(
            s.rendered.load(Relaxed) > 0,
            "Boot timed out: {:?}",
            s.updates.lock().unwrap().status
        );
        ensure!(
            s.audio_active(),
            "CoreAudio output could not be opened: {:?}",
            s.updates.lock().unwrap().status
        );
        let first = start.elapsed();
        s.event(Event(1, 0, 1, 0.8, 0));
        s.event(Event(1, 0, 0, 0., 0));
        s.event(Event(3, 23, 1, 0., 0));
        s.event(Event(3, 23, 0, 0., 0));
        s.event(Event(2, 12, 1, 0.85, 0));
        thread::sleep(Duration::from_millis(500));
        s.event(Event(2, 12, 0, 0., 0));
        thread::sleep(Duration::from_millis(500));
        let stop = Instant::now();
        let frames = s.rendered.load(Relaxed);
        let underruns = s.underruns.load(Relaxed);
        let played = s.played.load(Relaxed);
        println!(
            "{path}: CoreAudio first frame {:.2} ms, {frames} draws, {played} samples/channel delivered, {underruns} underrun callbacks",
            ms(first)
        );
        drop(s);
        println!("  stop/join {:.2} ms", ms(stop.elapsed()));
        ensure!(played > 22050, "Audio stopped or failed during session");
        ensure!(underruns == 0, "CoreAudio underrun during acceptance");
    }
    Ok(())
}
fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}
fn pattern(kind: usize) -> Vec<u16> {
    (0..PIXELS)
        .map(|i| {
            let x = i % SIDE;
            let y = i / SIDE;
            match kind {
                0 => 0,
                1 => {
                    if (40..56).contains(&y) && (20..220).contains(&x) {
                        0xf800
                    } else {
                        0
                    }
                }
                2 => {
                    if (82..108).contains(&y) && (20..180).contains(&x) && (x + 2 * y) % 13 < 10 {
                        (i as u16).wrapping_mul(73)
                    } else {
                        0
                    }
                }
                _ => (i as u16).wrapping_mul(18353),
            }
        })
        .collect()
}

fn trace(args: &[String]) -> Result<()> {
    ensure!(args.len() == 1, "Usage: fm1-desktop mirror-trace trace.txt");
    let origin = Instant::now();
    let mut sender = Sender::new(origin, true);
    let mut time = 1480;
    let mut messages = vec!["1300:f07d564c02000000f7".to_owned()];
    for kind in [0, 1, 2] {
        let frame = pattern(kind);
        while let Some(p) = sender.next(&frame, origin + Duration::from_millis(time)) {
            if p == mirror::KEEPALIVE {
                break;
            }
            let hex = p.iter().map(|b| format!("{b:02x}")).collect::<String>();
            messages.push(format!("{time}:{hex}"));
            time += 12;
            sender.acknowledge(origin + Duration::from_millis(time));
        }
    }
    std::fs::write(&args[0], messages.join(";"))?;
    println!("{}", time + 60);
    Ok(())
}

struct Score {
    first: u64,
    settled: u64,
    packets: usize,
    bytes: usize,
    cpu: Duration,
    p95: u64,
}
fn simulate(initial: &[u16], frame: &[u16], coalesce: bool, known: bool, lose: bool) -> Score {
    let origin = Instant::now();
    let mut sender = Sender::new(origin, coalesce);
    if known {
        while let Some(p) = sender.next(initial, origin) {
            assert!(!p.is_empty());
            sender.acknowledge(origin);
        }
    }
    let start = Instant::now();
    let mut panel = initial.to_vec();
    let mut first = 0;
    let mut time = 0;
    let mut packets = 0;
    let mut bytes = 0;
    let mut acks = Vec::new();
    loop {
        let now = origin + Duration::from_millis(time);
        let Some(packet) = sender.next(frame, now) else {
            if panel == frame && (!lose || time > 250) {
                break;
            }
            time += 1;
            assert!(time < 30000, "sender failed to converge");
            continue;
        };
        packets += 1;
        bytes += packet.len();
        // The virtual receiver takes 2 ms plus a wire scheduling allowance.
        let latency = 2 + (packet.len() as u64).div_ceil(128);
        time += latency;
        mirror::apply(&packet, &mut panel);
        if first == 0 && panel != initial {
            first = time;
        }
        if lose && packets == 1 {
            continue;
        }
        assert!(sender.acknowledge(origin + Duration::from_millis(time)));
        acks.push(latency);
        if panel == frame && (known || bytes > 9) {
            break;
        }
    }
    acks.sort();
    Score {
        first,
        settled: time,
        packets,
        bytes,
        cpu: start.elapsed(),
        p95: acks.get(acks.len() * 95 / 100).copied().unwrap_or(0),
    }
}
fn repaint_overlay(priority: bool) -> (u64, u64) {
    let origin = Instant::now();
    let mut sender = Sender::new(origin, true);
    let old = pattern(3);
    let mut newest = old.clone();
    let marker = PIXELS - 24;
    newest[marker..marker + 8].fill(0x1f);
    let mut panel = pattern(0);
    let mut time = 0;
    let mut first = None;
    loop {
        let now = origin + Duration::from_millis(time);
        if priority && time == 30 {
            sender.update(Some(&old), &newest);
        }
        let frame = if time < 30 { &old } else { &newest };
        let Some(packet) = sender.next(frame, now) else {
            break;
        };
        time += 3;
        mirror::apply(&packet, &mut panel);
        sender.acknowledge(origin + Duration::from_millis(time));
        if time > 30 && panel[marker..marker + 8] == newest[marker..marker + 8] {
            first.get_or_insert(time - 30);
        }
        if time > 30 && panel == newest {
            break;
        }
    }
    (first.expect("overlay must arrive"), time - 30)
}

fn bench() -> Result<()> {
    println!(
        "Virtual Link model · assumed ACK 3 ms · complete SysEx bytes · host wall-clock encode/decode"
    );
    println!(
        "Workload / sender            first   settled   ACK p95   packets    bytes    host ms"
    );
    for (name, kind, known, lose) in [
        ("sparse rectangle", 1, true, false),
        ("irregular overlay", 2, true, false),
        ("full switch", 3, false, false),
        ("lost first ACK", 2, true, true),
    ] {
        for coalesce in [false, true] {
            let s = simulate(&pattern(0), &pattern(kind), coalesce, known, lose);
            println!(
                "{name:19} {:8} {:4} ms {:6} ms {:6} ms {:8} {:8} {:9.2}",
                if coalesce { "merged" } else { "rows" },
                s.first,
                s.settled,
                s.p95,
                s.packets,
                s.bytes,
                ms(s.cpu)
            );
        }
    }
    let (first, settled) = repaint_overlay(false);
    let (priority_first, priority_settled) = repaint_overlay(true);
    println!(
        "New marker during a full repaint · first / settled {first}/{settled} ms without priority, {priority_first}/{priority_settled} ms with priority"
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codec_round_trip_and_cap_across_patterns() {
        for i in 1..4 {
            for merged in [false, true] {
                let s = simulate(&pattern(0), &pattern(i), merged, false, false);
                assert!(s.packets > 0);
            }
        }
    }
    #[test]
    fn loss_and_latest_frame_converge() {
        assert!(simulate(&pattern(0), &pattern(2), true, true, true).settled > 3400);
        let now = Instant::now();
        let mut sender = Sender::new(now, true);
        let mut panel = pattern(0);
        let first = sender.next(&pattern(1), now).unwrap();
        for i in 0..100 {
            assert!(sender.next(&pattern(i % 4), now).is_none());
        }
        mirror::apply(&first, &mut panel);
        assert!(sender.acknowledge(now));
        let latest = pattern(2);
        while let Some(packet) = sender.next(&latest, now) {
            mirror::apply(&packet, &mut panel);
            assert!(sender.acknowledge(now));
        }
        assert_eq!(panel, latest);
        assert!(!sender.acknowledge(now));
    }
    #[test]
    fn reconnect_repaints_unknown_display() {
        let now = Instant::now();
        let mut panel = pattern(3);
        let latest = pattern(1);
        let mut sender = Sender::new(now, true);
        while let Some(packet) = sender.next(&latest, now) {
            mirror::apply(&packet, &mut panel);
            assert!(sender.acknowledge(now));
        }
        assert_eq!(panel, latest);
    }
}
