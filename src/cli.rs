use crate::{
    catalog,
    diag::{Diag, Target},
    firmware::{BLOCK, Firmware, Host, Input},
    paths,
    session::Session,
};
use anyhow::{Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

pub fn dispatch(args: &[String]) -> Option<Result<()>> {
    match args.first()?.as_str() {
        "probe" => Some(probe(&args[1..])),
        "run" => Some(crate::run::main(&args[1..])),
        "link-bench" => Some(crate::link_tools::bench(&args[1..])),
        "link-trace" => Some(crate::link_tools::trace(&args[1..])),
        "link-check" => Some(crate::link_tools::check(&args[1..])),
        "replay" => Some(replay(args[1..].iter().map(PathBuf::from).collect())),
        "audio-check" => Some(live(&args[1..])),
        "import" => Some(args[1..].iter().try_for_each(|path| {
            println!(
                "{}",
                catalog::import(paths::home(), Path::new(path))?.display()
            );
            Ok(())
        })),
        "raw" => Some(raw(&args[1..])),
        _ => None,
    }
}

fn probe(args: &[String]) -> Result<()> {
    ensure!(args.len() == 1, "Usage: fm1-desktop probe FILE.wasm");
    let bytes = catalog::bytes(Path::new(&args[0]))?;
    let host = Host::detached().with_diag(Diag::new(Target::Stderr, true)?);
    let mut fw = Firmware::boot(&bytes, host, 48000)?;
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
    let save = catalog::state(paths::home(), &bytes);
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
pub const KEY_UP: Input = Input::Key {
    id: 12,
    down: false,
    velocity: 0.,
};

pub const PLAY: [Input; 6] = [
    Input::Pad {
        id: 0,
        down: true,
        velocity: 0.8,
    },
    Input::Pad {
        id: 0,
        down: false,
        velocity: 0.,
    },
    Input::Button { id: 23, down: true },
    Input::Button {
        id: 23,
        down: false,
    },
    Input::Key {
        id: 12,
        down: true,
        velocity: 0.85,
    },
    Input::Encoder { id: 0, steps: 3. },
];

pub fn play(fw: &mut Firmware) -> Result<()> {
    PLAY.into_iter().try_for_each(|input| fw.input(input))
}
fn replay(paths: Vec<PathBuf>) -> Result<()> {
    ensure!(paths.len() >= 2, "Provide two or more firmware files");
    for path in &paths {
        let start = Instant::now();
        let bytes = catalog::bytes(path)?;
        let mut fw = Firmware::boot(&bytes, Host::detached(), 48000)?;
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
                fw.input(KEY_UP)?;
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
        let mut s = Session::start(
            path.into(),
            None,
            Box::new(|_| {}),
            Arc::new(|| {}),
            Diag::default(),
        );
        let meters = s.meters();
        while meters.rendered.load(Relaxed) == 0 && start.elapsed() < Duration::from_secs(45) {
            thread::sleep(Duration::from_millis(5));
        }
        ensure!(
            meters.rendered.load(Relaxed) > 0,
            "Boot timed out: {:?}",
            s.take().status
        );
        ensure!(
            s.audio_active(),
            "CoreAudio output could not be opened: {:?}",
            s.take().status
        );
        let first = start.elapsed();
        for input in &PLAY[..5] {
            s.event(*input);
        }
        thread::sleep(Duration::from_millis(500));
        s.event(KEY_UP);
        thread::sleep(Duration::from_millis(500));
        let stop = Instant::now();
        let meters = s.meters();
        let frames = meters.rendered.load(Relaxed);
        let blocks = meters.blocks.load(Relaxed);
        let underruns = meters.underruns.load(Relaxed);
        let played = meters.played.load(Relaxed);
        println!(
            "{path}: CoreAudio first frame {:.2} ms, {frames} draws ({:.1} ms), {blocks} blocks ({:.1} ms), {played} samples/channel delivered, {underruns} underrun callbacks",
            ms(first),
            ms(meters.draw_time()),
            ms(meters.audio_time())
        );
        drop(s);
        println!("  stop/join {:.2} ms", ms(stop.elapsed()));
        ensure!(played > 22050, "Audio stopped or failed during session");
        ensure!(underruns == 0, "CoreAudio underrun during acceptance");
    }
    Ok(())
}
pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}
