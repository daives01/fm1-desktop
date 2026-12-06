mod abi;
mod host;
mod wasm;

pub use abi::{BLOCK, HEIGHT, Input, Parameter, Touch, WIDTH};
pub use host::{Files, Host};
pub use wasm::Fault;

use crate::diag::{Diag, Event};
use abi::{AUDIO_BUFFER, Export, LINK_SIDE, Val};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Instant;

pub trait Guest: Send {
    fn has(&self, export: Export) -> bool;
    fn call(&mut self, export: Export, args: &[Val]) -> Result<Option<Val>>;
    fn read(&mut self, at: usize, out: &mut [u8]) -> Option<()>;
    fn memory_size(&mut self) -> usize;
    fn host(&mut self) -> &mut Host;
}

pub struct Picture {
    pub screen: Vec<u16>,
    pub link: Option<Vec<u16>>,
    pub stage: Option<Vec<u16>>,
}

struct Stage {
    width: u32,
    height: u32,
    visible: bool,
}

pub struct Firmware {
    guest: Box<dyn Guest>,
    sdk: i32,
    io: usize,
    link_serial: Option<u32>,
    params: Vec<Parameter>,
    stage: Option<Stage>,
}

impl Firmware {
    pub fn boot(bytes: &[u8], host: Host, rate: u32) -> Result<Self> {
        let diag = host.diag().clone();
        let began = Instant::now();
        let guest = wasm::Wasm::instantiate(bytes, host)?;
        diag.emit(Event::Boot {
            phase: "load",
            ms: ms(began),
        });
        let began = Instant::now();
        let mut fw = Self::new(Box::new(guest), rate)?;
        diag.emit(Event::Boot {
            phase: "init",
            ms: ms(began),
        });
        if diag.on() {
            fw.describe(&diag, bytes, rate);
        }
        Ok(fw)
    }

    fn describe(&mut self, diag: &Diag, bytes: &[u8], rate: u32) {
        diag.emit(Event::Firmware(json!({
            "sha256": format!("{:x}", Sha256::digest(bytes)),
            "sdk": self.sdk,
            "rate": rate,
            "params": self.params.len(),
            "stage": self.stage_size(),
            "link_screen": self.guest.has(Export::LinkScreen),
        })));
    }

    pub fn new(mut guest: Box<dyn Guest>, rate: u32) -> Result<Self> {
        use Export::*;
        for export in [SdkVersion, Init, Io, Audio, Event, Draw] {
            ensure!(
                guest.has(export),
                "Firmware does not export {}",
                export.name()
            );
        }
        let g = guest.as_mut();
        let sdk = int(g, SdkVersion, &[])?;
        ensure!(abi::supported(sdk), "Unsupported VIBE ABI {sdk}");
        g.call(Init, &[Val::F32(rate as f32)])
            .context("Firmware initialization failed")?;
        let io = usize::try_from(int(g, Io, &[])?).context("Invalid audio buffer")?;
        ensure!(
            io.checked_add(AUDIO_BUFFER)
                .is_some_and(|end| end <= g.memory_size()),
            "Invalid audio buffer"
        );
        let params = parameters(g)?;
        let stage = stage(g)?;
        Ok(Self {
            guest,
            sdk,
            io,
            link_serial: None,
            params,
            stage,
        })
    }

    pub fn input(&mut self, input: Input) -> Result<()> {
        match input {
            Input::SetParameter { index, value } => {
                if !self.params.is_empty() && value.is_finite() {
                    self.guest
                        .call(Export::ParamSet, &[Val::I32(index), Val::F32(value)])?;
                }
                return Ok(());
            }
            Input::ShowStage(visible) => {
                if let Some(stage) = &mut self.stage {
                    stage.visible = visible;
                }
            }
            _ => {}
        }
        if let Some(args) = input.event() {
            self.guest.call(Export::Event, &args)?;
        }
        Ok(())
    }

    pub fn audio(&mut self, out: &mut [[f32; 2]; BLOCK]) -> Result<()> {
        self.guest
            .call(Export::Audio, &[Val::I32(BLOCK as i32), Val::I32(0)])?;
        let mut data = [[0; BLOCK * 4]; 2];
        for (ch, buffer) in data.iter_mut().enumerate() {
            self.guest
                .read(self.io + (ch + 1) * 256 * 4, buffer)
                .context("Invalid audio buffer")?;
        }
        for (i, frame) in out.iter_mut().enumerate() {
            for (sample, channel) in frame.iter_mut().zip(&data) {
                let raw = f32::from_le_bytes(channel[i * 4..i * 4 + 4].try_into()?);
                *sample = if raw.is_finite() {
                    raw.clamp(-1., 1.)
                } else {
                    0.
                };
            }
        }
        Ok(())
    }

    pub fn picture(&mut self) -> Result<Picture> {
        let ptr = int(self.guest.as_mut(), Export::Draw, &[])?;
        let screen = self.pixels(ptr, WIDTH * HEIGHT)?;
        let mut link = None;
        if self.guest.has(Export::LinkScreen) {
            let at = int(self.guest.as_mut(), Export::LinkScreen, &[])?;
            let descriptor = array(self.guest.as_mut(), at).context("Invalid Link descriptor")?;
            let (serial, ptr) = abi::link_screen(descriptor);
            if ptr != 0 && self.link_serial != Some(serial) {
                link = Some(self.pixels(ptr, LINK_SIDE * LINK_SIDE)?);
                self.link_serial = Some(serial);
            }
        }
        let mut stage = None;
        if let Some(&Stage {
            width,
            height,
            visible: true,
        }) = self.stage.as_ref()
        {
            let ptr = int(self.guest.as_mut(), Export::StageDraw, &[])?;
            if ptr != 0 {
                stage = Some(self.pixels(ptr, (width * height) as usize)?);
            }
        }
        Ok(Picture {
            screen,
            link,
            stage,
        })
    }

    fn pixels(&mut self, ptr: i32, n: usize) -> Result<Vec<u16>> {
        let at = usize::try_from(ptr).context("Invalid framebuffer address")?;
        let mut data = vec![0; n * 2];
        self.guest
            .read(at, &mut data)
            .context("Framebuffer exceeds memory")?;
        Ok(data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect())
    }

    pub fn stage_size(&self) -> Option<(u32, u32)> {
        self.stage.as_ref().map(|s| (s.width, s.height))
    }

    pub fn parameters(&mut self) -> Result<Vec<Parameter>> {
        for p in &mut self.params {
            let value = float(self.guest.as_mut(), Export::ParamValue, p.index)?;
            if value.is_finite() {
                p.value = value;
            }
        }
        Ok(self.params.clone())
    }

    pub fn save(&mut self) -> Result<()> {
        self.input(Input::Save)?;
        self.flush()
    }

    pub fn flush(&mut self) -> Result<()> {
        self.guest.host().flush()
    }
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.
}

fn int(guest: &mut dyn Guest, export: Export, args: &[Val]) -> Result<i32> {
    match guest.call(export, args)? {
        Some(Val::I32(n)) => Ok(n),
        _ => bail!("{} did not return an integer", export.name()),
    }
}

fn float(guest: &mut dyn Guest, export: Export, index: i32) -> Result<f32> {
    match guest.call(export, &[Val::I32(index)])? {
        Some(Val::F32(n)) => Ok(n),
        _ => bail!("{} did not return a float", export.name()),
    }
}

fn array<const N: usize>(guest: &mut dyn Guest, ptr: i32) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    guest.read(usize::try_from(ptr).ok()?, &mut bytes)?;
    Some(bytes)
}

fn string(guest: &mut dyn Guest, ptr: u32) -> Option<String> {
    let mut bytes = [0; 96];
    let at = ptr as usize;
    let n = guest.memory_size().checked_sub(at)?.min(bytes.len());
    guest.read(at, &mut bytes[..n])?;
    let end = bytes[..n].iter().position(|&b| b == 0)?;
    Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

fn parameters(guest: &mut dyn Guest) -> Result<Vec<Parameter>> {
    use Export::*;
    let mut params = Vec::new();
    if ![ParamCount, ParamInfo, ParamValue, ParamSet]
        .into_iter()
        .all(|export| guest.has(export))
    {
        return Ok(params);
    }
    for index in 0..int(guest, ParamCount, &[])?.clamp(0, 256) {
        let ptr = int(guest, ParamInfo, &[Val::I32(index)])?;
        let Some(meta) = array(guest, ptr).filter(|_| ptr > 0) else {
            continue;
        };
        let info = abi::param_info(meta);
        let name = string(guest, info.name).unwrap_or_else(|| format!("Parameter {}", index + 1));
        let value = float(guest, ParamValue, index)?;
        if info.min.is_finite() && info.max.is_finite() && info.min <= info.max && value.is_finite()
        {
            params.push(Parameter {
                index,
                name,
                min: info.min,
                max: info.max,
                value,
            });
        }
    }
    Ok(params)
}

fn stage(guest: &mut dyn Guest) -> Result<Option<Stage>> {
    if !guest.has(Export::StageInfo) || !guest.has(Export::StageDraw) {
        return Ok(None);
    }
    let ptr = int(guest, Export::StageInfo, &[])?;
    Ok(array(guest, ptr)
        .filter(|_| ptr > 0)
        .and_then(abi::stage_info)
        .map(|(width, height)| Stage {
            width,
            height,
            visible: false,
        }))
}

pub fn rgba(pixels: &[u16]) -> Vec<u8> {
    pixels
        .iter()
        .flat_map(|p| {
            let r = (p >> 11) as u8;
            let g = ((p >> 5) & 63) as u8;
            let b = (p & 31) as u8;
            [
                (r << 3) | (r >> 2),
                (g << 2) | (g >> 4),
                (b << 3) | (b >> 2),
                255,
            ]
        })
        .collect()
}

pub mod fixtures {
    pub const SYNTH: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/synth.wasm"));
    pub const PLAIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/plain.wasm"));
    pub const LIBRARY: [(&str, &[u8]); 2] = [("Checkerboard", PLAIN), ("Test Synth", SYNTH)];
}

#[cfg(test)]
mod tests {
    use super::{host::GuestMemory, *};
    use crate::media::Media;
    use std::{collections::VecDeque, fs};

    #[test]
    fn synth_fixture_plays_draws_edits_stages_and_restores_its_save() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("fm1-firmware-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let host = Host::new(Files::open(&dir)?, Media::default());
        let mut fw = Firmware::boot(fixtures::SYNTH, host, 48000)?;
        assert!(
            Files::open(&dir).is_err(),
            "a second session must not open the same state"
        );

        let mut out = [[0.; 2]; BLOCK];
        fw.audio(&mut out)?;
        assert_eq!(out[0], [0.5, -0.25]);

        let held = |fw: &mut Firmware| -> Result<u16> { Ok(fw.picture()?.screen[0]) };
        assert_eq!(held(&mut fw)?, 0);
        fw.input(Input::midi(&[0x90, 60, 100]))?;
        fw.input(Input::Key {
            id: 3,
            down: true,
            velocity: 1.,
        })?;
        assert_eq!(held(&mut fw)?, 2);
        fw.input(Input::midi(&[0x90, 60, 0]))?;
        assert_eq!(held(&mut fw)?, 1);

        let params = fw.parameters()?;
        let summary: Vec<_> = params
            .iter()
            .map(|p| (p.name.as_str(), p.min, p.max, p.value))
            .collect();
        assert_eq!(
            summary,
            [
                ("Cutoff", 0., 1., 0.5),
                ("Resonance", 0., 1., 0.25),
                ("Steps", 0., 16., 4.)
            ]
        );
        fw.input(Input::SetParameter {
            index: 2,
            value: 8.,
        })?;
        assert_eq!(fw.parameters()?[2].value, 8.);

        assert_eq!(fw.stage_size(), Some((160, 120)));
        assert!(fw.picture()?.stage.is_none());
        fw.input(Input::ShowStage(true))?;
        assert_eq!(fw.picture()?.stage.map(|s| s.len()), Some(160 * 120));

        assert_eq!(fw.picture()?.screen[1], 0);
        fw.save()?;
        drop(fw);
        let mut restored = Firmware::boot(
            fixtures::SYNTH,
            Host::new(Files::open(&dir)?, Media::default()),
            48000,
        )?;
        assert_eq!(restored.picture()?.screen[1], u16::from(b's'));
        drop(restored);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn plain_memory_fixture_runs_without_optional_exports() -> Result<()> {
        let mut fw = Firmware::boot(fixtures::PLAIN, Host::detached(), 44100)?;
        let picture = fw.picture()?;
        assert_eq!((picture.screen[0], picture.screen[40]), (0x04df, 0x2945));
        assert!(picture.link.is_none() && picture.stage.is_none());
        assert!(fw.parameters()?.is_empty() && fw.stage_size().is_none());
        fw.save()
    }

    struct Fake {
        memory: Vec<u8>,
        sdk: i32,
        io: i32,
        links: VecDeque<(u32, i32)>,
        host: Host,
    }

    impl Fake {
        fn boot(sdk: i32, io: i32, links: &[(u32, i32)]) -> Result<Firmware> {
            let fake = Self {
                memory: vec![0; 320 * 1024],
                sdk,
                io,
                links: links.iter().copied().collect(),
                host: Host::detached(),
            };
            Firmware::new(Box::new(fake), 48000)
        }
    }

    impl Guest for Fake {
        fn has(&self, export: Export) -> bool {
            !matches!(
                export,
                Export::ParamCount
                    | Export::ParamInfo
                    | Export::ParamValue
                    | Export::ParamSet
                    | Export::StageInfo
                    | Export::StageDraw
            )
        }

        fn call(&mut self, export: Export, _: &[Val]) -> Result<Option<Val>> {
            Ok(match export {
                Export::SdkVersion => Some(Val::I32(self.sdk)),
                Export::Io => Some(Val::I32(self.io)),
                Export::Draw => Some(Val::I32(0)),
                Export::LinkScreen => {
                    let (serial, ptr) = self.links.pop_front().unwrap_or_default();
                    self.memory[16..20].copy_from_slice(&serial.to_le_bytes());
                    self.memory[20..24].copy_from_slice(&ptr.to_le_bytes());
                    Some(Val::I32(16))
                }
                _ => None,
            })
        }

        fn read(&mut self, at: usize, out: &mut [u8]) -> Option<()> {
            self.memory.as_slice().read(at, out)
        }

        fn memory_size(&mut self) -> usize {
            self.memory.len()
        }

        fn host(&mut self) -> &mut Host {
            &mut self.host
        }
    }

    #[test]
    fn firmware_rejects_bad_guests_and_sends_each_link_image_once() -> Result<()> {
        let error = |result: Result<Firmware>| format!("{:#}", result.err().unwrap());
        assert!(error(Fake::boot(9, 0, &[])).contains("Unsupported VIBE ABI 9"));
        assert!(error(Fake::boot(8, 320 * 1024 - 100, &[])).contains("Invalid audio buffer"));
        assert!(error(Fake::boot(8, -1, &[])).contains("Invalid audio buffer"));

        let mut fw = Fake::boot(8, 0, &[(1, 0), (1, 4096), (1, 4096), (2, 4096), (3, -4)])?;
        let sent: Vec<bool> = (0..4)
            .map(|_| fw.picture().map(|p| p.link.is_some()))
            .collect::<Result<_>>()?;
        assert_eq!(sent, [false, true, false, true]);
        assert!(fw.picture().is_err());
        Ok(())
    }
}
