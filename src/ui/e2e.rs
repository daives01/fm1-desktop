use super::{
    State,
    controls::{BLOCK, Button},
    scene::KNOBS,
};
use crate::{
    catalog::Entry,
    firmware::{HEIGHT, WIDTH},
    fs, hub, paths,
    session::Tone,
};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

struct Pinned {
    file: &'static str,
    url: &'static str,
    sha256: &'static str,
}

const SLOOPS: [Pinned; 2] = [
    Pinned {
        file: "sloop-2.8.5.wasm",
        url: "https://play.thefirmwarehub.com/firmware/sloop.wasm?v=da93c3d17d",
        sha256: "da93c3d17d0404f123c6fbaae69633153c833a2e46821ae3bd6fabff2792cc42",
    },
    Pinned {
        file: "sloop-2.8.5.fwsc",
        url: "https://thefirmwarehub.com/fw/sloop-2.8.5.fwsc",
        sha256: "b0446effb840740a3aa5c386ce004e79334e4f833d48d82a9eb5edbfde92ae67",
    },
];

const RATE: f32 = 48_000.;
const BOOTED: f64 = 3.;
const C2: f32 = 65.41;
const WHITE_KEYS: [i32; 16] = [0, 2, 4, 6, 7, 9, 11, 12, 14, 16, 18, 19, 21, 23, 24, 26];

static FETCHING: Mutex<()> = Mutex::new(());
static BENCHES: AtomicUsize = AtomicUsize::new(0);

impl Pinned {
    fn path(&self) -> PathBuf {
        let _fetching = FETCHING.lock().unwrap_or_else(PoisonError::into_inner);
        let exe = std::env::current_exe().unwrap();
        let path = exe
            .ancestors()
            .nth(3)
            .unwrap()
            .join("test-firmware")
            .join(self.file);
        let pinned = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes)) == self.sha256;
        if fs::read(&path).is_ok_and(|bytes| pinned(&bytes)) {
            return path;
        }
        let bytes = hub::fetch_with(self.url, 64 << 20, &[])
            .unwrap_or_else(|e| panic!("Download {} for the end-to-end tests: {e:#}", self.url));
        assert!(pinned(&bytes), "{} changed: pin its new SHA-256", self.url);
        paths::replace(&path, &bytes).unwrap();
        path
    }
}

struct Bench {
    s: State,
    saves: PathBuf,
    name: &'static str,
    clock: f64,
}

impl Bench {
    fn boot(firmware: &Pinned) -> Self {
        let saves = std::env::temp_dir().join(format!(
            "fm1-e2e-{}-{}",
            std::process::id(),
            BENCHES.fetch_add(1, Relaxed)
        ));
        let mut s = State::new();
        s.player.headless = true;
        s.player.saves = Some(saves.clone());
        s.library.entries = vec![Entry {
            path: firmware.path(),
            key: firmware.file.into(),
            name: firmware.file.into(),
            search: String::new(),
            update: false,
            hub: false,
            favorite: false,
        }];
        let mut bench = Self {
            s,
            saves,
            name: firmware.file,
            clock: 0.,
        };
        bench.reopen();
        bench
    }

    fn reopen(&mut self) {
        self.s.start(0);
        self.clock = 0.;
        self.wait(BOOTED);
        self.audio();
    }

    fn wait(&mut self, seconds: f64) {
        let session = self.s.player.session.as_mut().expect("a firmware runs");
        if let Err(error) = session.advance(Duration::from_secs_f64(seconds)) {
            panic!("{} failed at {:.2} s: {error:#}", self.name, self.clock);
        }
        self.clock += seconds;
        self.s.player.absorb(None);
        let status = &self.s.player.status;
        assert_ne!(status.tone, Tone::Fault, "{}: {}", self.name, status.text);
    }

    fn wait_until(&mut self, clock: f64) {
        self.wait((clock - self.clock).max(0.));
    }

    fn tap(&mut self, button: Button) {
        let held = self.s.button_down(button);
        self.wait(0.1);
        self.s.button_up(held);
        self.wait(0.2);
    }

    fn hold(&mut self, button: Button, during: impl FnOnce(&mut Self)) {
        let held = self.s.button_down(button);
        self.wait(0.2);
        during(self);
        self.s.button_up(held);
        self.wait(0.2);
    }

    fn turn(&mut self, knob: &str, steps: i32) {
        let id = KNOBS
            .iter()
            .find_map(|&(.., label, id)| (label == knob).then_some(id).flatten())
            .unwrap();
        self.s.turn(id, steps);
        self.wait(0.4);
    }

    fn pill(&mut self, key: i32) {
        self.s.press_key("bench", key);
        self.wait(0.1);
        self.s.release_key("bench");
        self.wait(0.1);
    }

    fn typed(&mut self, source: &'static str) {
        assert!(self.s.type_key(source, true));
        self.wait(0.1);
        self.s.type_key(source, false);
        self.wait(0.2);
    }

    fn pitch_of(&mut self, source: &'static str) -> f32 {
        self.audio();
        assert!(self.s.type_key(source, true));
        self.wait(0.3);
        let heard = self.audio();
        self.s.type_key(source, false);
        self.wait(0.3);
        pitch(&heard[heard.len() / 3..])
    }

    fn bar(&mut self) -> Vec<f32> {
        self.audio();
        self.tap(Button::Play);
        self.wait(2.1);
        let heard = self.audio();
        self.tap(Button::Play);
        onsets(&heard)
    }

    fn screen(&self) -> Vec<u16> {
        self.s.player.session.as_ref().unwrap().screen()
    }

    fn audio(&mut self) -> Vec<f32> {
        let session = self.s.player.session.as_ref().unwrap();
        session.audio().iter().map(|[l, r]| (l + r) / 2.).collect()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.s.player.session = None;
        let _ = fs::remove_dir_all(&self.saves);
    }
}

fn each<T: Sync, R: Send>(items: &[T], job: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let lanes = thread::available_parallelism().map_or(4, |n| n.get());
    items
        .chunks(lanes)
        .flat_map(|chunk| {
            thread::scope(|scope| {
                let running: Vec<_> = chunk.iter().map(|item| scope.spawn(|| job(item))).collect();
                running
                    .into_iter()
                    .map(|done| done.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
                    .collect::<Vec<_>>()
            })
        })
        .collect()
}

fn pitch(heard: &[f32]) -> f32 {
    let (shortest, longest) = (24, 1600);
    let span = heard.len() - longest;
    let fit: Vec<f32> = (shortest..longest)
        .map(|lag| {
            heard[..span]
                .iter()
                .zip(&heard[lag..])
                .map(|(a, b)| a * b)
                .sum()
        })
        .collect();
    let best = fit.iter().copied().fold(0., f32::max);
    assert!(best > 0., "no tone");
    let at = (1..fit.len() - 1)
        .find(|&i| fit[i] >= 0.9 * best && fit[i] >= fit[i - 1] && fit[i] >= fit[i + 1])
        .unwrap();
    RATE / (shortest + at) as f32
}

fn onsets(heard: &[f32]) -> Vec<f32> {
    let hop = (RATE * 0.005) as usize;
    let peaks: Vec<f32> = heard
        .chunks(hop)
        .map(|frame| frame.iter().fold(0., |m: f32, s| m.max(s.abs())))
        .collect();
    let loudest = peaks.iter().copied().fold(0., f32::max);
    let mut quiet = true;
    let mut found = Vec::new();
    for (i, &peak) in peaks.iter().enumerate() {
        if quiet && peak > loudest / 2. {
            found.push((i * hop) as f32 / RATE);
            quiet = false;
        } else if peak < loudest / 5. {
            quiet = true;
        }
    }
    found
}

fn near(heard: f32, expected: f32) -> bool {
    (heard / expected - 1.).abs() < 0.03
}

#[derive(Clone, Copy, Debug)]
enum Act {
    Turn(&'static str),
    Tap(Button),
}

struct Seen {
    before: Vec<u16>,
    after: Vec<u16>,
}

impl Seen {
    fn changed(&self) -> Vec<bool> {
        let mut cells = vec![false; (WIDTH / 8) * (HEIGHT / 8)];
        for (i, (a, b)) in self.before.iter().zip(&self.after).enumerate() {
            if a != b {
                cells[(i / WIDTH / 8) * (WIDTH / 8) + (i % WIDTH) / 8] = true;
            }
        }
        cells
    }

    fn ink(&self) -> Vec<bool> {
        self.after
            .iter()
            .map(|&p| {
                (p >> 11) * 255 / 31 > 150
                    || ((p >> 5) & 63) * 255 / 63 > 150
                    || (p & 31) * 255 / 31 > 150
            })
            .collect()
    }
}

fn overlap(a: &[bool], b: &[bool]) -> f32 {
    let count = |cells: &[bool]| cells.iter().filter(|c| **c).count();
    let both = a.iter().zip(b).filter(|(a, b)| **a && **b).count();
    both as f32 / count(a).min(count(b)).max(1) as f32
}

fn likeness(act: Act, vibe: &Seen, fm1: &Seen) -> f32 {
    match act {
        Act::Turn(_) => overlap(&vibe.changed(), &fm1.changed()),
        Act::Tap(_) => {
            let differ = vibe
                .ink()
                .iter()
                .zip(fm1.ink())
                .filter(|(a, b)| **a != *b)
                .count();
            -(differ as f32)
        }
    }
}

#[test]
fn every_knob_and_button_does_the_same_in_both_sloop_builds() {
    let knobs = KNOBS
        .iter()
        .filter(|k| k.4.is_some())
        .map(|k| Act::Turn(k.3));
    let buttons = BLOCK.into_iter().flatten().map(Act::Tap);
    let acts: Vec<Act> = knobs.chain(buttons).collect();
    let runs: Vec<(&Pinned, Act)> = SLOOPS
        .iter()
        .flat_map(|fw| acts.iter().map(move |&a| (fw, a)))
        .collect();
    let seen = each(&runs, |&(firmware, act)| {
        let mut bench = Bench::boot(firmware);
        let before = bench.screen();
        match act {
            Act::Turn(knob) => bench.turn(knob, 1),
            Act::Tap(button) => bench.tap(button),
        }
        bench.wait(0.3);
        Seen {
            before,
            after: bench.screen(),
        }
    });
    let (vibe, fm1) = seen.split_at(acts.len());
    let mut wrong = Vec::new();
    for (i, &act) in acts.iter().enumerate() {
        assert!(fm1[i].changed().contains(&true), "{act:?} changes nothing");
        let kind = |other: Act| std::mem::discriminant(&other) == std::mem::discriminant(&act);
        let closest = (0..acts.len())
            .filter(|&j| kind(acts[j]))
            .max_by(|&a, &b| {
                likeness(act, &vibe[i], &fm1[a]).total_cmp(&likeness(act, &vibe[i], &fm1[b]))
            })
            .unwrap();
        if closest != i {
            wrong.push(format!(
                "{act:?} on VIBE does what {:?} does on the FM-1",
                acts[closest]
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn keys_and_octave_controls_play_the_hardware_pitch_in_both_sloop_builds() {
    each(&SLOOPS, |firmware| {
        let mut bench = Bench::boot(firmware);
        let expect = |bench: &mut Bench, octave: i32, after: &str| {
            let heard = bench.pitch_of("a");
            let wanted = C2 * 2f32.powi(octave);
            assert!(
                near(heard, wanted),
                "{}: {after}: {heard:.1} Hz, not {wanted:.1}",
                firmware.file
            );
        };
        expect(&mut bench, 0, "the A key");
        let heard = bench.pitch_of("'");
        let wanted = C2 * 2f32.powf(17. / 12.);
        assert!(
            near(heard, wanted),
            "{}: the ' key: {heard:.1} Hz, not {wanted:.1}",
            firmware.file
        );
        bench.tap(Button::OctUp);
        expect(&mut bench, 1, "OCT+");
        bench.typed("x");
        expect(&mut bench, 2, "x");
        bench.typed("z");
        bench.typed("z");
        expect(&mut bench, 0, "z z");
        bench.tap(Button::OctDown);
        expect(&mut bench, -1, "OCT-");
    });
}

#[test]
fn a_beat_programmed_on_the_panel_plays_again_after_reopening() {
    each(&SLOOPS, |firmware| {
        let mut bench = Bench::boot(firmware);
        bench.turn("ALGORITHM", 3);
        bench.pill(WHITE_KEYS[0]);
        bench.hold(Button::Seq, |bench| {
            for step in [0, 4, 8, 12] {
                bench.pill(WHITE_KEYS[step]);
            }
        });
        let beat = |bench: &mut Bench, when: &str| {
            let kicks = bench.bar();
            let gaps: Vec<f32> = kicks.windows(2).map(|w| w[1] - w[0]).collect();
            assert!(
                kicks.len() == 4
                    && kicks[0] < 0.1
                    && gaps.iter().all(|&g| (g - 2. / 3.).abs() < 0.02),
                "{} {when}: kicks at {kicks:?}, not every 2/3 s at 90 BPM",
                firmware.file
            );
        };
        beat(&mut bench, "as programmed");
        bench.wait_until(22.);
        bench.reopen();
        beat(&mut bench, "after reopening");
    });
}
