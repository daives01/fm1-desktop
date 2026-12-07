use super::{
    Diag, Display, Engine, Event, Fault, INPUTS_PER_TURN, Input, Kind, Opened, Output, QUEUE, Run,
    SILENT_RATE, Session, Shared, Silent, Sink, Status, Tone, Wake, boot, ms, web_audio::Device,
};
use crate::{catalog, firmware, session_log, web::sleep};
use anyhow::Result;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::Ordering::Relaxed,
        mpsc::{Receiver, sync_channel},
    },
    time::Duration,
};
use web_time::Instant;

pub type Ended = Rc<Cell<bool>>;

pub fn start(
    path: PathBuf,
    previous: Option<Session>,
    output: Output,
    display: Display,
    wake: Wake,
    diag: Diag,
) -> Session {
    let (tx, rx) = sync_channel(QUEUE);
    let shared = Shared::new(wake, diag);
    let ended = Ended::default();
    let previous = previous.and_then(|session| {
        session.cancel();
        match &session.run {
            Run::Worker { ended, .. } => Some(ended.clone()),
            Run::Inline { .. } => None,
        }
    });
    wasm_bindgen_futures::spawn_local(work(
        path,
        previous,
        shared.clone(),
        rx,
        output,
        display,
        ended.clone(),
    ));
    Session {
        shared,
        run: Run::Worker { tx, ended },
    }
}

async fn work(
    path: PathBuf,
    previous: Option<Ended>,
    shared: Arc<Shared>,
    rx: Receiver<Input>,
    output: Output,
    display: Display,
    ended: Ended,
) {
    let requested = Instant::now();
    if let Some(previous) = previous {
        shared.status(Status::new(Tone::Busy, "Stopping previous firmware…"));
        while !previous.get() {
            sleep(Duration::from_millis(5)).await;
        }
    }
    if shared.stopped() {
        ended.set(true);
        return;
    }
    shared.diag.clock(Duration::ZERO);
    shared.diag.emit(Event::Session { firmware: &path });
    shared.diag.emit(Event::Boot {
        phase: "retire",
        ms: ms(requested),
    });
    let began = Instant::now();
    shared.status(Status::new(Tone::Busy, "Opening audio…"));
    let opened = open(output, &shared).await;
    shared
        .audio_open
        .store(opened.kind != Kind::Silent, Relaxed);
    shared.diag.emit(Event::Boot {
        phase: "audio",
        ms: ms(began),
    });
    shared.status(Status::new(Tone::Busy, "Loading firmware…"));
    let result = match load(&path, opened.sink, &shared).await {
        Ok(engine) => {
            let engine = engine.display(display).ready(opened.status, requested);
            run(engine, &shared, &rx).await
        }
        Err(e) => Err(e),
    };
    if let Err(e) = result {
        shared.diag.emit(Event::Error(&Fault::of(&e)));
        shared.status(Status::fault(&e));
    }
    shared.stop.store(true, Relaxed);
    ended.set(true);
}

async fn load(path: &Path, sink: Box<dyn Sink>, shared: &Arc<Shared>) -> Result<Engine> {
    firmware::prepare(&catalog::bytes(path)?).await?;
    boot(path, sink, shared)
}

async fn open(output: Output, shared: &Arc<Shared>) -> Opened {
    let (sink, status, kind): (Box<dyn Sink>, _, _) = match output {
        Output::Bridge(sink) => match sink {},
        Output::Silent => (
            Box::new(Silent(SILENT_RATE)),
            Status::new(Tone::Idle, "Silent"),
            Kind::Silent,
        ),
        Output::Device => match Device::open(shared.clone()).await {
            Ok(device) => {
                let label = format!("{:.1} kHz", f64::from(device.rate()) / 1000.);
                (
                    Box::new(device),
                    Status::new(Tone::Running, label),
                    Kind::Device,
                )
            }
            Err(e) => (
                Box::new(Silent(SILENT_RATE)),
                Status::new(Tone::Fault, format!("Silent · {e:#}")),
                Kind::Silent,
            ),
        },
    };
    Opened { sink, status, kind }
}

async fn run(mut engine: Engine, shared: &Arc<Shared>, rx: &Receiver<Input>) -> Result<()> {
    while !shared.stopped() {
        if shared.panic.swap(false, Relaxed) {
            while rx.try_recv().is_ok() {}
            engine.panic()?;
        }
        for input in rx.try_iter().take(INPUTS_PER_TURN) {
            engine.input(input)?;
        }
        let next = engine.step(Instant::now())?;
        sleep(next.saturating_duration_since(Instant::now())).await;
    }
    let began = Instant::now();
    let result = engine.save();
    session_log::write(format_args!("Firmware saved in {:.0} ms", ms(began)));
    result
}
