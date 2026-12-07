use fm1_bridge::{Bridge, Pulse, Token};
use std::{
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, OnceLock, atomic::AtomicBool, atomic::Ordering::Relaxed},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_millis(100);
const GRACE: Duration = Duration::from_millis(600);
const BUNDLE_ID: &str = "io.github.daives01.fm1desktop";
const INSTALLED: &str = "/Applications/FM-1 Desktop.app";
const NO_LAUNCH: &str = "FM1_AU_NO_LAUNCH";

pub struct Supervisor {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Supervisor {
    pub fn start(bridge: Arc<OnceLock<Bridge>>, token: Token, rate: u32, max_frames: u32) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = thread::spawn(move || run(&bridge, &flag, token, rate, max_frames));
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn run(bridge: &OnceLock<Bridge>, stop: &AtomicBool, token: Token, rate: u32, max_frames: u32) {
    let began = Instant::now();
    let mut launched = false;
    let mut pulses = None;
    while !stop.load(Relaxed) {
        let now = Instant::now();
        if bridge.get().is_none()
            && let Ok(opened) = Bridge::open()
        {
            let _ = bridge.set(opened);
        }
        let mut app_alive = false;
        if let Some(bridge) = bridge.get() {
            let (app, owner) = pulses.get_or_insert_with(|| {
                (
                    Pulse::stale(bridge.app_beat(), now),
                    Pulse::fresh(bridge.plugin_beat(), now),
                )
            });
            app_alive = app.alive(bridge.app_beat(), now);
            let owner_gone = !owner.alive(bridge.plugin_beat(), now);
            if bridge.claim(token, owner_gone) {
                bridge.request(rate, max_frames);
            }
        }
        if !app_alive && !launched && now.duration_since(began) > GRACE {
            launched = true;
            if std::env::var_os(NO_LAUNCH).is_none() {
                launch(false);
            }
        }
        thread::park_timeout(TICK);
    }
    if let Some(bridge) = bridge.get() {
        bridge.release(token);
    }
}

pub fn launch(foreground: bool) {
    let flag: &[&str] = if foreground { &[] } else { &["-g"] };
    let open = |args: &[&str]| {
        Command::new("open")
            .args(flag)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    };
    if !open(&["-b", BUNDLE_ID]) && Path::new(INSTALLED).exists() {
        open(&[INSTALLED]);
    }
}
