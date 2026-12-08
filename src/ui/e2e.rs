use super::{
    State,
    controls::{BLOCK, Button, Control},
    scene::KNOBS,
};
use crate::{catalog::Entry, diag, fs, hub, paths, session::Tone};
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

const SLOOP: Pinned = Pinned {
    file: "sloop-2.8.5.fwsc",
    url: "https://thefirmwarehub.com/fw/sloop-2.8.5.fwsc",
    sha256: "b0446effb840740a3aa5c386ce004e79334e4f833d48d82a9eb5edbfde92ae67",
};

const BOOT_SCREEN: u64 = 0x0362_4dd2_db21_6549;
const SCREENS: [(&str, u64); 19] = [
    ("SELECT", 0xd200_8c07_f0d5_f9e9),
    ("PRESETS", 0x1ecd_8053_1b50_b991),
    ("ALGORITHM", 0xf5a6_fd99_4dc8_cef1),
    ("KNOB1", 0x1473_8559_2558_9876),
    ("KNOB2", 0x7902_8ab2_f997_9c28),
    ("KNOB3", 0x736a_2610_e57c_3467),
    ("KNOB4", 0x3254_24e7_3511_ad16),
    ("FX", 0xdfa7_18ca_de0c_ee86),
    ("SEL", 0xa65c_9993_1974_29da),
    ("ENV", 0x1341_93ac_c9c1_791c),
    ("LFO", 0x942f_8a0c_d39f_b936),
    ("EDIT", 0x5b62_c917_15c1_87ab),
    ("GLO", 0x2e16_d690_ae84_cc54),
    ("HOME", 0x0199_ff38_fedb_faf3),
    ("SAVE", 0xf9fe_1aeb_33ae_5de3),
    ("ARP", 0x62f5_5738_fdbb_95a3),
    ("SEQ", 0xd482_6d9d_bd5b_b883),
    ("PLAY\nSTOP", 0x6d2c_20cd_ab67_de32),
    ("REC", 0x86f1_caac_1f04_7016),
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
    fn boot() -> Self {
        let firmware = &SLOOP;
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
        self.s.button_down(button);
        self.wait(0.1);
        self.s.button_up(button);
        self.wait(0.2);
    }

    fn hold(&mut self, button: Button, during: impl FnOnce(&mut Self)) {
        self.s.button_down(button);
        self.wait(0.2);
        during(self);
        self.s.button_up(button);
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

impl Act {
    fn label(self) -> &'static str {
        match self {
            Act::Turn(knob) => knob,
            Act::Tap(button) => button.legend(),
        }
    }
}

#[test]
fn every_knob_and_button_shows_its_own_page_on_sloop() {
    let knobs = KNOBS
        .iter()
        .filter(|k| k.4.is_some())
        .map(|k| Act::Turn(k.3));
    let buttons = BLOCK.into_iter().flatten().map(Act::Tap);
    let acts: Vec<Act> = knobs.chain(buttons).collect();
    assert_eq!(acts.len(), SCREENS.len());
    let expected = |label: &str| SCREENS.iter().find(|s| s.0 == label).map(|s| s.1);
    let seen = each(&acts, |&act| {
        let mut bench = Bench::boot();
        let before = diag::fnv(&bench.screen());
        match act {
            Act::Turn(knob) => bench.turn(knob, 1),
            Act::Tap(button) => bench.tap(button),
        }
        bench.wait(0.3);
        (before, diag::fnv(&bench.screen()))
    });
    let mut wrong = Vec::new();
    for (act, &(before, after)) in acts.iter().zip(&seen) {
        let label = act.label();
        assert_eq!(before, BOOT_SCREEN, "SLOOP booted to a different screen");
        if expected(label) == Some(after) {
            continue;
        }
        wrong.push(match SCREENS.iter().find(|s| s.1 == after) {
            Some((other, _)) => format!("{label} does what {other} does"),
            None if after == before => format!("{label} changes nothing"),
            None => format!("{label} shows a screen no control showed"),
        });
    }
    let observed: Vec<String> = acts
        .iter()
        .zip(&seen)
        .map(|(act, (_, after))| format!("({:?}, {:#x}),", act.label(), after))
        .collect();
    assert!(
        wrong.is_empty(),
        "{wrong:#?}\nIf SLOOP or the emulator changed on purpose, check each control's page by hand \
         (fm1-desktop run with --screen-at) and record these screens:\n{}",
        observed.join("\n")
    );
}

#[test]
fn keys_and_octave_controls_play_the_hardware_pitch() {
    let mut bench = Bench::boot();
    let expect = |bench: &mut Bench, octave: i32, after: &str| {
        let heard = bench.pitch_of("a");
        let wanted = C2 * 2f32.powi(octave);
        assert!(
            near(heard, wanted),
            "{after}: {heard:.1} Hz, not {wanted:.1}"
        );
    };
    expect(&mut bench, 0, "the A key");
    let heard = bench.pitch_of("'");
    let wanted = C2 * 2f32.powf(17. / 12.);
    assert!(
        near(heard, wanted),
        "the ' key: {heard:.1} Hz, not {wanted:.1}"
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
}

#[test]
fn a_beat_programmed_on_the_panel_plays_again_after_reopening() {
    let mut bench = Bench::boot();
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
            kicks.len() == 4 && kicks[0] < 0.1 && gaps.iter().all(|&g| (g - 2. / 3.).abs() < 0.02),
            "{when}: kicks at {kicks:?}, not every 2/3 s at 90 BPM"
        );
    };
    beat(&mut bench, "as programmed");
    bench.wait_until(22.);
    bench.reopen();
    beat(&mut bench, "after reopening");
}

#[test]
fn the_panel_lights_up_as_sloop_lights_the_fm1() {
    let mut bench = Bench::boot();
    let keys = |bench: &Bench, lit: bool| -> Vec<i32> {
        (0..27)
            .filter(|&k| {
                let light = bench.s.light(Control::Key(k));
                if lit {
                    light == 1.
                } else {
                    light > 0. && light < 1.
                }
            })
            .collect()
    };
    let home = Control::Button(Button::Home.id());
    assert_eq!(bench.s.light(home), 1., "HOME on SLOOP's home page");
    assert_eq!(keys(&bench, false), [0; 0], "the synth track marks no keys");
    bench.turn("ALGORITHM", 3);
    assert_eq!(
        keys(&bench, false),
        [0, 7, 14, 21],
        "the drum track's kit marks"
    );
    bench.s.key(3, true);
    bench.wait(0.2);
    assert_eq!(keys(&bench, true), [3], "a held key");
    bench.s.key(3, false);
    bench.wait(0.3);
    assert_eq!(keys(&bench, true), [0; 0]);
}
