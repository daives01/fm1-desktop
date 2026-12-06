use std::{
    ffi::CString,
    io,
    sync::atomic::{
        AtomicU32, AtomicU64,
        Ordering::{AcqRel, Acquire, Relaxed, Release},
    },
    time::{Duration, Instant},
};

pub const NAME: &str = "/fm1-desktop";
pub const RING_FRAMES: usize = 16384;
pub const MIDI_SLOTS: usize = 256;
pub const STATUS_BYTES: usize = 128;
pub const STALE: Duration = Duration::from_millis(500);
pub const AHEAD: usize = 512;

const MAGIC: u64 = 0x464d_3144_4252_4447;
const VERSION: u32 = 1;
const STATUS_WORDS: usize = STATUS_BYTES / 4;

#[repr(C, align(128))]
struct Cursor(AtomicU64);

#[repr(C)]
struct Layout {
    magic: AtomicU64,
    version: AtomicU32,
    rate: AtomicU32,
    max_frames: AtomicU32,
    status_seq: AtomicU32,
    status_len: AtomicU32,
    status: [AtomicU32; STATUS_WORDS],
    app_beat: AtomicU64,
    plugin_beat: AtomicU64,
    owner: AtomicU64,
    underruns: AtomicU64,
    audio_write: Cursor,
    audio_read: Cursor,
    midi_write: Cursor,
    midi_read: Cursor,
    midi: [AtomicU32; MIDI_SLOTS],
    audio: [AtomicU32; RING_FRAMES * 2],
}

pub struct Bridge {
    layout: *const Layout,
}

// SAFETY: the mapping holds only atomics and the pointer stays valid until drop.
unsafe impl Send for Bridge {}
// SAFETY: every access goes through atomics.
unsafe impl Sync for Bridge {}

impl Bridge {
    pub fn create() -> io::Result<Self> {
        Self::create_at(NAME)
    }

    pub fn open() -> io::Result<Self> {
        Self::open_at(NAME)
    }

    pub fn create_at(name: &str) -> io::Result<Self> {
        Self::map(name, true)
    }

    pub fn open_at(name: &str) -> io::Result<Self> {
        Self::map(name, false)
    }

    pub fn unlink(name: &str) {
        if let Ok(name) = CString::new(name) {
            // SAFETY: name is a valid C string.
            unsafe { libc::shm_unlink(name.as_ptr()) };
        }
    }

    fn map(name: &str, create: bool) -> io::Result<Self> {
        let size = size_of::<Layout>();
        let name = CString::new(name).map_err(io::Error::other)?;
        let flags = libc::O_RDWR | if create { libc::O_CREAT } else { 0 };
        // SAFETY: name is a valid C string.
        let fd = unsafe { libc::shm_open(name.as_ptr(), flags, 0o600 as libc::c_uint) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let result = Self::attach(fd, size, create);
        // SAFETY: the mapping outlives the descriptor.
        unsafe { libc::close(fd) };
        let bridge = Self { layout: result? };
        let l = bridge.l();
        let ready = l.magic.load(Acquire) == MAGIC && l.version.load(Relaxed) == VERSION;
        if create && !ready {
            l.version.store(VERSION, Relaxed);
            l.magic.store(MAGIC, Release);
        } else if !ready {
            return Err(io::Error::other("bridge is not initialised"));
        }
        Ok(bridge)
    }

    fn attach(fd: libc::c_int, size: usize, create: bool) -> io::Result<*const Layout> {
        if create {
            // SAFETY: fd is an open shared memory object.
            if unsafe { libc::ftruncate(fd, size as libc::off_t) } != 0 {
                return Err(io::Error::last_os_error());
            }
        } else {
            let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
            // SAFETY: fd is open and stat is writable.
            if unsafe { libc::fstat(fd, stat.as_mut_ptr()) } != 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: fstat succeeded.
            if (unsafe { stat.assume_init() }.st_size as usize) < size {
                return Err(io::Error::other("bridge is not initialised"));
            }
        }
        // SAFETY: maps size bytes of fd, which ftruncate or fstat confirmed.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(ptr.cast::<Layout>())
    }

    fn l(&self) -> &Layout {
        // SAFETY: the mapping is page aligned, Layout-sized, valid until drop, and all-zero bits are valid atomics.
        unsafe { &*self.layout }
    }

    pub fn app_beat(&self) -> u64 {
        self.l().app_beat.load(Acquire)
    }

    pub fn beat_app(&self) {
        self.l().app_beat.fetch_add(1, Release);
    }

    pub fn plugin_beat(&self) -> u64 {
        self.l().plugin_beat.load(Acquire)
    }

    pub fn beat_plugin(&self) {
        self.l().plugin_beat.fetch_add(1, Release);
    }

    pub fn owner(&self) -> u64 {
        self.l().owner.load(Acquire)
    }

    pub fn claim(&self, token: u64, stale: bool) -> bool {
        let owner = &self.l().owner;
        let current = owner.load(Acquire);
        if current == token {
            return true;
        }
        if current != 0 && !stale {
            return false;
        }
        owner
            .compare_exchange(current, token, AcqRel, Acquire)
            .is_ok()
    }

    pub fn release(&self, token: u64) {
        let _ = self.l().owner.compare_exchange(token, 0, AcqRel, Relaxed);
    }

    pub fn rate(&self) -> u32 {
        self.l().rate.load(Relaxed)
    }

    pub fn max_frames(&self) -> u32 {
        self.l().max_frames.load(Relaxed)
    }

    pub fn request(&self, rate: u32, max_frames: u32) {
        self.l().rate.store(rate, Relaxed);
        self.l().max_frames.store(max_frames, Relaxed);
    }

    pub fn underruns(&self) -> u64 {
        self.l().underruns.load(Relaxed)
    }

    pub fn underrun(&self) {
        self.l().underruns.fetch_add(1, Relaxed);
    }

    pub fn set_status(&self, text: &str) {
        let l = self.l();
        let bytes = &text.as_bytes()[..floor(text, STATUS_BYTES)];
        let seq = l.status_seq.load(Relaxed) | 1;
        l.status_seq.store(seq, Release);
        l.status_len.store(bytes.len() as u32, Relaxed);
        for (i, word) in l.status.iter().enumerate() {
            let mut packed = [0; 4];
            if let Some(chunk) = bytes.chunks(4).nth(i) {
                packed[..chunk.len()].copy_from_slice(chunk);
            }
            word.store(u32::from_le_bytes(packed), Relaxed);
        }
        l.status_seq.store(seq.wrapping_add(1), Release);
    }

    pub fn status(&self) -> String {
        let l = self.l();
        for _ in 0..8 {
            let before = l.status_seq.load(Acquire);
            if before & 1 == 1 {
                continue;
            }
            let len = (l.status_len.load(Relaxed) as usize).min(STATUS_BYTES);
            let mut bytes = Vec::with_capacity(STATUS_BYTES);
            for word in &l.status {
                bytes.extend_from_slice(&word.load(Relaxed).to_le_bytes());
            }
            bytes.truncate(len);
            if l.status_seq.load(Acquire) == before {
                return String::from_utf8_lossy(&bytes).into_owned();
            }
        }
        String::new()
    }

    pub fn queued(&self) -> usize {
        let l = self.l();
        let read = l.audio_read.0.load(Acquire);
        let write = l.audio_write.0.load(Acquire);
        (write.saturating_sub(read) as usize).min(RING_FRAMES)
    }

    pub fn push_audio(&self, frames: &[[f32; 2]]) -> usize {
        let l = self.l();
        let write = l.audio_write.0.load(Relaxed);
        let count = frames.len().min(RING_FRAMES - self.queued());
        for (i, frame) in frames[..count].iter().enumerate() {
            let at = ((write as usize + i) % RING_FRAMES) * 2;
            l.audio[at].store(frame[0].to_bits(), Relaxed);
            l.audio[at + 1].store(frame[1].to_bits(), Relaxed);
        }
        l.audio_write.0.store(write + count as u64, Release);
        count
    }

    pub fn pop_audio(&self, out: &mut [[f32; 2]]) -> usize {
        let l = self.l();
        let read = l.audio_read.0.load(Relaxed);
        let count = out.len().min(self.queued());
        for (i, frame) in out[..count].iter_mut().enumerate() {
            let at = ((read as usize + i) % RING_FRAMES) * 2;
            *frame = [
                f32::from_bits(l.audio[at].load(Relaxed)),
                f32::from_bits(l.audio[at + 1].load(Relaxed)),
            ];
        }
        l.audio_read.0.store(read + count as u64, Release);
        count
    }

    pub fn push_midi(&self, bytes: &[u8]) -> bool {
        let l = self.l();
        if !(1..=3).contains(&bytes.len()) || bytes[0] == 0xf0 {
            return false;
        }
        let write = l.midi_write.0.load(Relaxed);
        if write - l.midi_read.0.load(Acquire) >= MIDI_SLOTS as u64 {
            return false;
        }
        let mut packed = [0; 4];
        packed[..bytes.len()].copy_from_slice(bytes);
        packed[3] = bytes.len() as u8;
        l.midi[write as usize % MIDI_SLOTS].store(u32::from_le_bytes(packed), Relaxed);
        l.midi_write.0.store(write + 1, Release);
        true
    }

    pub fn pop_midi(&self) -> Option<([u8; 3], usize)> {
        let l = self.l();
        let read = l.midi_read.0.load(Relaxed);
        if read == l.midi_write.0.load(Acquire) {
            return None;
        }
        let packed = l.midi[read as usize % MIDI_SLOTS]
            .load(Relaxed)
            .to_le_bytes();
        l.midi_read.0.store(read + 1, Release);
        Some(([packed[0], packed[1], packed[2]], packed[3] as usize))
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // SAFETY: unmaps the region mapped in attach.
        unsafe { libc::munmap(self.layout.cast_mut().cast(), size_of::<Layout>()) };
    }
}

fn floor(text: &str, max: usize) -> usize {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}

pub struct Pulse {
    last: u64,
    seen: Instant,
}

impl Pulse {
    pub fn stale(beat: u64, now: Instant) -> Self {
        Self {
            last: beat,
            seen: now.checked_sub(STALE).unwrap_or(now),
        }
    }

    pub fn fresh(beat: u64, now: Instant) -> Self {
        Self {
            last: beat,
            seen: now,
        }
    }

    pub fn alive(&mut self, beat: u64, now: Instant) -> bool {
        if beat != self.last {
            self.last = beat;
            self.seen = now;
        }
        now.saturating_duration_since(self.seen) < STALE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_mappings_share_rings() {
        let name = format!("/fm1-test-{}", std::process::id());
        let app = Bridge::create_at(&name).unwrap();
        let plugin = Bridge::open_at(&name).unwrap();
        Bridge::unlink(&name);
        let (mut sent, mut got) = (0, 0);
        let mut out = [[0.; 2]; 1000];
        for round in 0..60 {
            let chunk: Vec<_> = (0..700)
                .map(|i| [(sent + i) as f32, -((sent + i) as f32)])
                .collect();
            assert_eq!(app.push_audio(&chunk), 700);
            sent += 700;
            let n = plugin.pop_audio(&mut out[..600 + round]);
            for frame in &out[..n] {
                assert_eq!(*frame, [got as f32, -(got as f32)]);
                got += 1;
            }
        }
        assert!(sent > 2 * RING_FRAMES);
        assert_eq!(plugin.queued(), sent - got);
        let mut tail = [[0.; 2]; 20000];
        assert_eq!(plugin.pop_audio(&mut tail), sent - got);
        assert_eq!(plugin.pop_audio(&mut tail), 0);
        assert_eq!(app.push_audio(&tail[..RING_FRAMES + 5]), RING_FRAMES);

        assert!(app.pop_midi().is_none());
        assert!(plugin.push_midi(&[0x90, 60, 100]));
        assert!(plugin.push_midi(&[0xc0, 5]));
        assert!(!plugin.push_midi(&[0xf0, 1, 2, 3]));
        assert_eq!(app.pop_midi(), Some(([0x90, 60, 100], 3)));
        assert_eq!(app.pop_midi(), Some(([0xc0, 5, 0], 2)));
        assert_eq!(app.pop_midi(), None);

        app.set_status("Jiant FM");
        assert_eq!(plugin.status(), "Jiant FM");
        assert!(plugin.claim(7, false));
        assert!(!app.claim(8, false));
        assert!(app.claim(8, true));
    }
}
