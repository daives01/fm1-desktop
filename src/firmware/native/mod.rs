mod flash;
mod panel;

use super::{BLOCK, HEIGHT, Host, Input, LINES, Led, Leds, Picture, WIDTH, ms};
use crate::{
    diag::{Diag, Event},
    link::SIDE as LINK_SIDE,
};
use anyhow::{Result, anyhow, bail, ensure};
use flash::Flash;
use fm1_soc::{
    Board, Stock,
    machine::{Machine, Options},
    stock_from_package,
};
use panel::Panel;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
};
use web_time::Instant;

const SOURCE_RATE: u32 = 44_100;
const CLOCK_MHZ: u64 = 240;
const SLICE: u32 = 20_000;
const SLICES: usize = 4_000;
const SCREEN_SIDE: usize = 320;
const LIT: f32 = 0.05;
const GLOW: f32 = 0.001;

pub struct Native {
    machine: Machine,
    host: Host,
    panel: Panel,
    flash: Flash,
    step: f64,
    phase: f64,
    fifo: VecDeque<[f32; 2]>,
    halted: bool,
    console: usize,
    line: String,
    shown: Option<u32>,
    screen: Vec<u16>,
}

impl Native {
    pub fn boot(bytes: &[u8], host: Host, rate: u32) -> Result<Self> {
        let diag = host.diag().clone();
        let began = Instant::now();
        let stock = package(bytes)?;
        diag.emit(Event::Boot {
            phase: "load",
            ms: ms(began),
        });
        let began = Instant::now();
        let identity = stock.identity.clone();
        let options = Options {
            mhz: CLOCK_MHZ,
            jit: true,
            ..Options::default()
        };
        let mut machine = catch_unwind(AssertUnwindSafe(|| Machine::from_stock(stock, &options)))
            .map_err(|_| anyhow!("The emulator failed to start the firmware"))?;
        let flash = Flash::open(host.dir());
        if let Err(error) = flash.restore(&mut machine) {
            diag.emit(Event::Error(&format!("{error:#}")));
        }
        diag.emit(Event::Boot {
            phase: "init",
            ms: ms(began),
        });
        if diag.on() {
            diag.emit(Event::Firmware(json!({
                "sha256": format!("{:x}", Sha256::digest(bytes)),
                "kind": "native",
                "identity": identity,
                "board": "FM-1",
                "rate": rate,
                "link_screen": true,
            })));
        }
        Ok(Self {
            machine,
            host,
            panel: Panel::new(),
            flash,
            step: f64::from(SOURCE_RATE) / f64::from(rate),
            phase: 0.,
            fifo: VecDeque::new(),
            halted: false,
            console: 0,
            line: String::new(),
            shown: None,
            screen: vec![0; WIDTH * HEIGHT],
        })
    }

    pub fn set_rate(&mut self, rate: u32) {
        self.step = f64::from(SOURCE_RATE) / f64::from(rate);
    }

    pub fn input(&mut self, input: Input) -> Result<()> {
        self.panel.apply(&mut self.machine, input);
        Ok(())
    }

    pub fn audio(&mut self, out: &mut [[f32; 2]; BLOCK]) -> Result<()> {
        let need = (BLOCK as f64 * self.step).ceil() as usize + 2;
        let ran = self.fill(need);
        for frame in out.iter_mut() {
            let a = self.fifo.front().copied().unwrap_or_default();
            let b = self.fifo.get(1).copied().unwrap_or(a);
            let t = self.phase as f32;
            *frame = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            self.phase += self.step;
            while self.phase >= 1. {
                self.phase -= 1.;
                self.fifo.pop_front();
            }
        }
        self.console();
        ran
    }

    pub fn picture(&mut self) -> Result<Picture> {
        let lcd = &self.machine.soc.lcd;
        let mut link = None;
        if self.shown != Some(lcd.revision) {
            self.shown = Some(lcd.revision);
            link = Some(lcd.fb.clone());
            let margin = (WIDTH - SCREEN_SIDE) / 2;
            for (y, row) in self
                .screen
                .as_chunks_mut::<WIDTH>()
                .0
                .iter_mut()
                .enumerate()
            {
                let source = &lcd.fb[y * LINK_SIDE / SCREEN_SIDE * LINK_SIDE..][..LINK_SIDE];
                for (x, px) in row[margin..margin + SCREEN_SIDE].iter_mut().enumerate() {
                    *px = source[x * LINK_SIDE / SCREEN_SIDE];
                }
            }
        }
        Ok(Picture {
            screen: self.screen.clone(),
            link,
            leds: leds(self.machine.soc.periph.led_shown()),
        })
    }

    pub fn flush(&mut self) -> Result<()> {
        for _ in 0..SLICES {
            if !self.machine.soc.flash.busy() || self.step().is_err() {
                break;
            }
        }
        self.flash.save(&self.machine)
    }

    fn fill(&mut self, need: usize) -> Result<()> {
        for _ in 0..SLICES {
            if self.fifo.len() >= need {
                break;
            }
            self.step()?;
        }
        Ok(())
    }

    fn step(&mut self) -> Result<()> {
        let ran = catch_unwind(AssertUnwindSafe(|| self.machine.run(SLICE))).unwrap_or_else(|p| {
            let said = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned());
            Err(format!(
                "the emulator failed ({})",
                said.as_deref().unwrap_or("a panic")
            ))
        });
        if let Err(why) = ran {
            self.machine.halt(why.clone());
            if !mem::replace(&mut self.halted, true) {
                self.host.diag().emit(Event::Halt(&why));
            }
            bail!("Firmware halted: {why}");
        }
        let audio = mem::take(&mut self.machine.soc.periph.audio);
        self.fifo.extend(
            audio
                .as_chunks::<2>()
                .0
                .iter()
                .map(|f| [f32::from(f[0]) / 32768., f32::from(f[1]) / 32768.]),
        );
        Ok(())
    }

    fn console(&mut self) {
        let console = &self.machine.soc.console;
        if console.len() <= self.console {
            return;
        }
        let diag: &Diag = self.host.diag();
        if diag.on() {
            let text = String::from_utf8_lossy(&console[self.console..]);
            self.line.extend(text.chars().filter(|&c| c != '\0'));
            while let Some(end) = self.line.find('\n') {
                let line: String = self.line.drain(..=end).collect();
                if !line.trim().is_empty() {
                    diag.emit(Event::Log(line.trim_end()));
                }
            }
        }
        self.console = console.len();
    }
}

fn leds(shown: [f32; LINES]) -> Leds {
    shown.map(|fraction| {
        if fraction >= LIT {
            Led::Lit
        } else if fraction >= GLOW {
            Led::Glow
        } else {
            Led::Off
        }
    })
}

pub fn check(bytes: &[u8]) -> Result<()> {
    package(bytes).map(drop)
}

fn package(bytes: &[u8]) -> Result<Stock> {
    let stock = catch_unwind(|| stock_from_package(bytes, None))
        .map_err(|_| anyhow!("Malformed firmware package"))?
        .map_err(|e| anyhow!("Invalid firmware package: {e}"))?;
    ensure!(
        stock.board == Board::Fm1,
        "Only FM-1 firmware packages are supported"
    );
    Ok(stock)
}
