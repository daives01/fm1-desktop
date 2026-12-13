use crate::fs;
use anyhow::{Context, Result, ensure};
use std::{
    io::{BufWriter, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const SILENCE: f32 = 0.0005;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Pcm16,
    Pcm24,
    Float32,
}

impl Format {
    fn bytes(self) -> u16 {
        match self {
            Format::Pcm16 => 2,
            Format::Pcm24 => 3,
            Format::Float32 => 4,
        }
    }
}

pub struct Wav {
    file: BufWriter<fs::File>,
    rate: u32,
    format: Format,
    frames: u64,
    done: bool,
}

impl Wav {
    pub fn create(path: &Path, rate: u32, format: Format) -> Result<Self> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut file = BufWriter::new(
            fs::File::create(path).with_context(|| format!("Create {}", path.display()))?,
        );
        file.write_all(&header(rate, format, 0))?;
        Ok(Self {
            file,
            rate,
            format,
            frames: 0,
            done: false,
        })
    }

    fn remaining(&self) -> u64 {
        let overhead = if self.format == Format::Float32 {
            50
        } else {
            36
        };
        (u64::from(u32::MAX) - overhead) / (2 * u64::from(self.format.bytes())) - self.frames
    }

    pub fn push(&mut self, frames: &[[f32; 2]]) -> Result<()> {
        ensure!(
            frames.len() as u64 <= self.remaining(),
            "WAV size limit reached"
        );
        for sample in frames.iter().flatten() {
            match self.format {
                Format::Pcm16 => self
                    .file
                    .write_all(&((sample * 32767.).round() as i16).to_le_bytes())?,
                Format::Pcm24 => {
                    let value = (sample.clamp(-1., 1.) * 8_388_607.).round() as i32;
                    self.file.write_all(&value.to_le_bytes()[..3])?;
                }
                Format::Float32 => self.file.write_all(&sample.to_le_bytes())?,
            }
        }
        self.frames += frames.len() as u64;
        Ok(())
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn finish(&mut self) -> Result<()> {
        if std::mem::replace(&mut self.done, true) {
            return Ok(());
        }
        let header = header(self.rate, self.format, self.frames);
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header)?;
        self.file.flush()?;
        Ok(())
    }
}

impl Drop for Wav {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

fn header(rate: u32, format: Format, frames: u64) -> Vec<u8> {
    let width = format.bytes();
    let align = 2 * width;
    let data = (frames * u64::from(align)) as u32;
    let float = format == Format::Float32;
    let fmt: u32 = if float { 18 } else { 16 };
    let fact: u32 = if float { 12 } else { 0 };
    let mut h = Vec::with_capacity(58);
    h.extend(b"RIFF");
    h.extend((4 + 8 + fmt + fact + 8 + data).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(fmt.to_le_bytes());
    h.extend(if float { 3u16 } else { 1 }.to_le_bytes());
    h.extend(2u16.to_le_bytes());
    h.extend(rate.to_le_bytes());
    h.extend((rate * u32::from(align)).to_le_bytes());
    h.extend(align.to_le_bytes());
    h.extend((width * 8).to_le_bytes());
    if float {
        h.extend(0u16.to_le_bytes());
        h.extend(b"fact");
        h.extend(4u32.to_le_bytes());
        h.extend((frames as u32).to_le_bytes());
    }
    h.extend(b"data");
    h.extend(data.to_le_bytes());
    h
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub path: PathBuf,
    pub format: Format,
    pub wait: bool,
}

#[derive(Debug)]
pub enum Command {
    Start(Request),
    Stop,
}

#[derive(Debug, PartialEq)]
pub enum Note {
    Started {
        path: PathBuf,
    },
    Saved {
        path: PathBuf,
        frames: u64,
        rate: u32,
        full: bool,
    },
    Cancelled,
    Failed(String),
}

enum State {
    Idle,
    Armed(Request),
    Taking { wav: Wav, path: PathBuf },
}

pub struct Recorder {
    rate: u32,
    state: State,
}

impl Recorder {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            state: State::Idle,
        }
    }

    pub fn command(&mut self, command: Command) -> Option<Note> {
        match command {
            Command::Start(request) if matches!(self.state, State::Idle) => {
                if request.wait {
                    self.state = State::Armed(request);
                    None
                } else {
                    self.open(request)
                }
            }
            Command::Start(_) => None,
            Command::Stop => self.stop(),
        }
    }

    pub fn feed(&mut self, frames: &[[f32; 2]]) -> Option<Note> {
        let State::Armed(request) = &self.state else {
            return self.write(frames);
        };
        let at = frames
            .iter()
            .position(|f| f.iter().any(|s| s.abs() > SILENCE))?;
        let request = request.clone();
        let started = self.open(request);
        self.write(&frames[at..]).or(started)
    }

    pub fn stop(&mut self) -> Option<Note> {
        let (mut wav, path) = match std::mem::replace(&mut self.state, State::Idle) {
            State::Taking { wav, path } => (wav, path),
            State::Armed(_) => return Some(Note::Cancelled),
            State::Idle => return None,
        };
        Some(match wav.finish() {
            Ok(()) => Note::Saved {
                path,
                frames: wav.frames(),
                rate: wav.rate(),
                full: wav.remaining() == 0,
            },
            Err(error) => Note::Failed(format!("{error:#}")),
        })
    }

    pub fn elapsed_ms(&self) -> u64 {
        match &self.state {
            State::Taking { wav, .. } => wav.frames() * 1000 / u64::from(self.rate),
            _ => 0,
        }
    }

    fn open(&mut self, request: Request) -> Option<Note> {
        match Wav::create(&request.path, self.rate, request.format) {
            Ok(wav) => {
                let path = request.path;
                self.state = State::Taking {
                    wav,
                    path: path.clone(),
                };
                Some(Note::Started { path })
            }
            Err(error) => {
                self.state = State::Idle;
                Some(Note::Failed(format!("{error:#}")))
            }
        }
    }

    fn write(&mut self, frames: &[[f32; 2]]) -> Option<Note> {
        let State::Taking { wav, .. } = &mut self.state else {
            return None;
        };
        let count = frames.len().min(wav.remaining() as usize);
        if let Err(error) = wav.push(&frames[..count]) {
            self.state = State::Idle;
            return Some(Note::Failed(format!("{error:#}")));
        }
        if wav.remaining() == 0 {
            return self.stop();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le(bytes: &[u8]) -> u32 {
        bytes.iter().rev().fold(0, |n, b| n << 8 | u32::from(*b))
    }

    #[test]
    fn the_last_block_stops_at_a_whole_frame_within_the_riff_limit() -> Result<()> {
        let path = std::env::temp_dir().join(format!("fm1-limit-{}.wav", std::process::id()));
        for format in [Format::Float32, Format::Pcm24] {
            let mut recorder = Recorder::new(48000);
            recorder.command(Command::Start(Request {
                path: path.clone(),
                format,
                wait: false,
            }));
            let State::Taking { wav, .. } = &mut recorder.state else {
                panic!("expected an open take")
            };
            wav.frames = wav.remaining() - 1;
            let Some(Note::Saved {
                frames, full: true, ..
            }) = recorder.feed(&[[0.; 2]; 128])
            else {
                panic!("expected the size limit to finalize the take")
            };
            let bytes = fs::read(&path)?;
            fs::remove_file(&path)?;
            let stride = u64::from(format.bytes()) * 2;
            let size = u64::from(le(&bytes[4..8]));
            assert_eq!(size, frames * stride + bytes.len() as u64 - stride - 8);
            assert!(size + stride > u64::from(u32::MAX));
        }
        Ok(())
    }

    #[test]
    fn a_take_waits_for_sound_and_leaves_a_valid_float_wav() -> Result<()> {
        let path = std::env::temp_dir().join(format!("fm1-record-{}.wav", std::process::id()));
        let mut recorder = Recorder::new(48000);
        let request = Request {
            path: path.clone(),
            format: Format::Float32,
            wait: true,
        };
        assert_eq!(recorder.command(Command::Start(request)), None);
        assert_eq!(recorder.feed(&[[0.; 2]; 64]), None);
        assert!(!path.exists());
        let mut block = [[0.; 2]; 64];
        block[10] = [0.5, -0.25];
        assert_eq!(
            recorder.feed(&block),
            Some(Note::Started { path: path.clone() })
        );
        recorder.feed(&[[0.1, 0.2]; 16]);
        let Some(Note::Saved { frames, .. }) = recorder.stop() else {
            panic!("expected a saved take");
        };
        assert_eq!(frames, 54 + 16);

        let bytes = fs::read(&path)?;
        fs::remove_file(&path)?;
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(le(&bytes[4..8]) as usize, bytes.len() - 8);
        assert_eq!(le(&bytes[20..22]), 3);
        assert_eq!(le(&bytes[24..28]), 48000);
        assert_eq!(&bytes[50..54], b"data");
        assert_eq!(le(&bytes[54..58]) as usize, 70 * 8);
        assert_eq!(bytes.len(), 58 + 70 * 8);
        let first = f32::from_le_bytes(bytes[58..62].try_into()?);
        let second = f32::from_le_bytes(bytes[62..66].try_into()?);
        assert_eq!((first, second), (0.5, -0.25));
        Ok(())
    }
}
