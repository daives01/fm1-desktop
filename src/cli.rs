use crate::{
    catalog,
    diag::{Diag, Target},
    firmware::{BLOCK, Firmware, Host, Input},
    hub, paths,
    session::{Output, Session},
};
use anyhow::{Context, Result, ensure};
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
        "bridge" => Some(serve(&args[1..])),
        "hub" => Some(hub_command(&args[1..])),
        "import" => Some(args[1..].iter().try_for_each(|path| {
            println!(
                "{}",
                catalog::import(paths::home(), Path::new(path))?.display()
            );
            Ok(())
        })),
        _ => None,
    }
}

const HUB_USAGE: &str =
    "Usage: fm1-desktop hub list [QUERY] | get ID... | remove ID... | update | refresh";

fn hub_command(args: &[String]) -> Result<()> {
    let home = paths::home();
    let diag = Diag::new(Target::Stderr, std::env::var_os("FM1_DEV").is_some())?;
    let (command, rest) = args.split_first().context(HUB_USAGE)?;
    if command == "refresh" || hub::stale(home) {
        match hub::refresh(home) {
            Err(error) if command == "refresh" || hub::load(home).items.is_empty() => {
                return Err(error);
            }
            Err(error) => eprintln!("Using the cached catalog: {error:#}"),
            Ok(()) => (),
        }
    }
    let catalog = hub::load(home);
    let installed = hub::installed(home);
    match command.as_str() {
        "refresh" => println!("{} firmware", catalog.items.len()),
        "list" => {
            let query = rest.join(" ").to_lowercase();
            for item in catalog.items.iter().filter(|i| i.search().contains(&query)) {
                let status = match installed.get(&item.id) {
                    None => "",
                    Some(i) if item.is_update(i) => "update",
                    Some(_) => "installed",
                };
                println!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    item.id,
                    item.source().name(),
                    item.version,
                    item.installs,
                    item.kind,
                    item.author,
                    status,
                    item.name
                );
            }
        }
        "get" => {
            ensure!(!rest.is_empty(), HUB_USAGE);
            for id in rest {
                let item = catalog
                    .find(id)
                    .with_context(|| format!("No firmware {id} in the Hub"))?;
                println!("{}", hub::get(home, item, &diag)?.display());
            }
        }
        "remove" => {
            ensure!(!rest.is_empty(), HUB_USAGE);
            for id in rest {
                hub::remove(home, id)?;
                let mut favorites = catalog::favorites(home);
                if favorites.remove(id) {
                    catalog::save_favorites(home, &favorites)?;
                }
            }
        }
        "update" => {
            for item in catalog.updates(&installed) {
                println!("{} {}", item.id, item.version);
                hub::get(home, item, &diag)?;
            }
        }
        _ => anyhow::bail!(HUB_USAGE),
    }
    Ok(())
}

fn probe(args: &[String]) -> Result<()> {
    ensure!(args.len() == 1, "Usage: fm1-desktop probe FIRMWARE");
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
            Output::Device,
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

fn serve(args: &[String]) -> Result<()> {
    const USAGE: &str = "Usage: fm1-desktop bridge FIRMWARE [--for SECONDS]";
    let (path, rest) = args.split_first().context(USAGE)?;
    let seconds = match rest {
        [] => None,
        [flag, seconds] if flag == "--for" => Some(seconds.parse::<f64>().context(USAGE)?),
        _ => anyhow::bail!(USAGE),
    };
    let diag = Diag::new(Target::Stderr, true)?;
    let service = crate::bridge::Service::start(diag.clone(), || {})?;
    let name = Path::new(path).file_stem().unwrap_or_default();
    service.firmware(&name.to_string_lossy());
    service.library([&*name.to_string_lossy()].into_iter(), Some(0));
    let until = seconds.map(|s| Instant::now() + Duration::from_secs_f64(s));
    let mut running = None;
    let mut session = None;
    while until.is_none_or(|until| Instant::now() < until) {
        let output = |service: &crate::bridge::Service| {
            service.sink().map_or(Output::Silent, Output::Bridge)
        };
        let refused = session.as_ref().is_some_and(Session::needs_restart);
        if running != Some(service.attached()) && !refused {
            running = Some(service.attached());
            if let Some(session) = &session {
                session.switch_output(output(&service));
            }
        }
        if session.is_none() || refused {
            let output = output(&service);
            running = Some(service.attached());
            session = Some(Session::start(
                path.into(),
                session.take(),
                output,
                Box::new(|_| {}),
                Arc::new(|| {}),
                diag.clone(),
            ));
            service.route(session.as_ref().and_then(Session::controls));
        }
        if let Some(rgba) = session.as_ref().and_then(|s| s.take().rgba) {
            service.frame(&rgba);
        }
        thread::sleep(Duration::from_millis(20));
    }
    service.route(None);
    drop(session);
    Ok(())
}
