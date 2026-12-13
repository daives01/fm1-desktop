use std::{
    ffi::CString,
    io,
    num::NonZeroU64,
    sync::atomic::{
        AtomicU32, AtomicU64,
        Ordering::{AcqRel, Acquire, Relaxed, Release},
        fence,
    },
    time::{Duration, Instant},
};

pub const NAME: &str = "/fm1-desktop";
pub const RING_FRAMES: usize = 16384;
pub const MIDI_SLOTS: usize = 256;
pub const STATUS_BYTES: usize = 128;
pub const STALE: Duration = Duration::from_millis(500);
pub const AHEAD: usize = 512;
pub const SCREEN_SIDE: usize = 240;
pub const SCREEN_PIXELS: usize = SCREEN_SIDE * SCREEN_SIDE;
pub const LIBRARY_SLOTS: usize = 512;
pub const NAME_BYTES: usize = 64;

const MAGIC: u64 = 0x464d_3144_4252_4447;
const VERSION: u32 = 3;
const STATUS_WORDS: usize = STATUS_BYTES / 4;
const SCREEN_WORDS: usize = SCREEN_PIXELS / 2;
const NAME_WORDS: usize = NAME_BYTES / 4;
const NO_CURRENT: u32 = u32::MAX;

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
    slice_frames: AtomicU32,
    midi_overflow: AtomicU32,
    audio_write: Cursor,
    audio_read: Cursor,
    midi_write: Cursor,
    midi_read: Cursor,
    midi: [AtomicU32; MIDI_SLOTS],
    audio: [AtomicU32; RING_FRAMES * 2],
    view_beat: AtomicU64,
    screen_seq: AtomicU32,
    library_seq: AtomicU32,
    library_count: AtomicU32,
    current: AtomicU32,
    select_seq: AtomicU32,
    select_index: AtomicU32,
    screen: [AtomicU32; SCREEN_WORDS],
    names: [AtomicU32; LIBRARY_SLOTS * NAME_WORDS],
}

const _: () = assert!(std::mem::offset_of!(Layout, audio_write) == 256);

pub struct Bridge {
    layout: *const Layout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token(NonZeroU64);

impl Token {
    pub fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(1);
        let id = (u64::from(std::process::id()) << 32) | u64::from(COUNTER.fetch_add(1, Relaxed));
        Self(NonZeroU64::new(id).unwrap_or(NonZeroU64::MIN))
    }
}

impl Default for Token {
    fn default() -> Self {
        Self::new()
    }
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
        Self::map(name, true).or_else(|_| {
            Self::unlink(name);
            Self::map(name, true)
        })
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
        let (layout, fresh) = result?;
        let bridge = Self { layout };
        let l = bridge.l();
        if fresh {
            l.version.store(VERSION, Relaxed);
            l.magic.store(MAGIC, Release);
        } else if l.magic.load(Acquire) != MAGIC || l.version.load(Relaxed) != VERSION {
            return Err(io::Error::other("bridge is from another version"));
        }
        Ok(bridge)
    }

    fn attach(fd: libc::c_int, size: usize, create: bool) -> io::Result<(*const Layout, bool)> {
        let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: fd is open and stat is writable.
        if unsafe { libc::fstat(fd, stat.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fstat succeeded.
        let existing = unsafe { stat.assume_init() }.st_size as usize;
        let fresh = create && existing == 0;
        if fresh {
            // SAFETY: fd is an open, empty shared memory object.
            if unsafe { libc::ftruncate(fd, size as libc::off_t) } != 0 {
                return Err(io::Error::last_os_error());
            }
        } else if existing < size {
            return Err(io::Error::other("bridge is from another version"));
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
        Ok((ptr.cast::<Layout>(), fresh))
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

    pub fn beat_plugin(&self, frames: u32) {
        self.l().slice_frames.fetch_max(frames, Relaxed);
        self.l().plugin_beat.fetch_add(1, Release);
    }

    pub fn ahead(&self) -> usize {
        let frames = self.l().slice_frames.load(Relaxed) as usize;
        (frames + AHEAD / 2).clamp(AHEAD, RING_FRAMES)
    }

    pub fn owner(&self) -> Option<Token> {
        NonZeroU64::new(self.l().owner.load(Acquire)).map(Token)
    }

    pub fn claim(&self, token: Token, owner_gone: bool) -> bool {
        let owner = &self.l().owner;
        let current = owner.load(Acquire);
        if current == token.0.get() {
            return true;
        }
        if current != 0 && !owner_gone {
            return false;
        }
        let claimed = owner
            .compare_exchange(current, token.0.get(), AcqRel, Acquire)
            .is_ok();
        if claimed {
            self.l().slice_frames.store(0, Relaxed);
        }
        claimed
    }

    pub fn release(&self, token: Token) {
        let _ = self
            .l()
            .owner
            .compare_exchange(token.0.get(), 0, AcqRel, Relaxed);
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

    pub fn view_beat(&self) -> u64 {
        self.l().view_beat.load(Acquire)
    }

    pub fn beat_view(&self) {
        self.l().view_beat.fetch_add(1, Release);
    }

    pub fn publish_screen(&self, pixels: &[u16]) {
        let l = self.l();
        if pixels.len() != SCREEN_PIXELS {
            return;
        }
        write_seq(&l.screen_seq, || {
            for (word, pair) in l.screen.iter().zip(pixels.as_chunks::<2>().0) {
                word.store(u32::from(pair[0]) | u32::from(pair[1]) << 16, Relaxed);
            }
        });
    }

    pub fn screen_seq(&self) -> u32 {
        self.l().screen_seq.load(Acquire) / 2
    }

    pub fn read_screen(&self, out: &mut Vec<u16>) -> Option<u32> {
        let l = self.l();
        read_seq(&l.screen_seq, || {
            out.clear();
            for word in &l.screen {
                let pair = word.load(Relaxed);
                out.extend([pair as u16, (pair >> 16) as u16]);
            }
        })
        .map(|seq| seq / 2)
    }

    pub fn set_library<'a>(&self, names: impl IntoIterator<Item = &'a str>) {
        let l = self.l();
        write_seq(&l.library_seq, || {
            let mut count = 0;
            for (slot, name) in names.into_iter().take(LIBRARY_SLOTS).enumerate() {
                let bytes = &name.as_bytes()[..floor(name, NAME_BYTES)];
                for (i, word) in l.names[slot * NAME_WORDS..][..NAME_WORDS]
                    .iter()
                    .enumerate()
                {
                    let mut packed = [0; 4];
                    if let Some(chunk) = bytes.chunks(4).nth(i) {
                        packed[..chunk.len()].copy_from_slice(chunk);
                    }
                    word.store(u32::from_le_bytes(packed), Relaxed);
                }
                count += 1;
            }
            l.library_count.store(count, Relaxed);
        });
    }

    pub fn library_version(&self) -> u32 {
        self.l().library_seq.load(Acquire) / 2
    }

    pub fn library(&self) -> Option<(u32, Vec<String>)> {
        let l = self.l();
        let mut names = Vec::new();
        let seq = read_seq(&l.library_seq, || {
            names.clear();
            let count = (l.library_count.load(Relaxed) as usize).min(LIBRARY_SLOTS);
            for slot in 0..count {
                let mut bytes = Vec::with_capacity(NAME_BYTES);
                for word in &l.names[slot * NAME_WORDS..][..NAME_WORDS] {
                    bytes.extend_from_slice(&word.load(Relaxed).to_le_bytes());
                }
                bytes.truncate(bytes.iter().position(|b| *b == 0).unwrap_or(NAME_BYTES));
                names.push(String::from_utf8_lossy(&bytes).into_owned());
            }
        })?;
        Some((seq / 2, names))
    }

    pub fn set_current(&self, index: Option<usize>) {
        let value = index.map_or(NO_CURRENT, |i| i as u32);
        self.l().current.store(value, Release);
    }

    pub fn current(&self) -> Option<usize> {
        Some(self.l().current.load(Acquire))
            .filter(|i| *i != NO_CURRENT)
            .map(|i| i as usize)
    }

    pub fn request_select(&self, index: usize) {
        let l = self.l();
        l.select_index.store(index as u32, Relaxed);
        l.select_seq.fetch_add(1, Release);
    }

    pub fn select_seq(&self) -> u32 {
        self.l().select_seq.load(Acquire)
    }

    pub fn selected(&self) -> usize {
        self.l().select_index.load(Relaxed) as usize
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
            l.midi_overflow.store(1, Release);
            return false;
        }
        let mut packed = [0; 4];
        packed[..bytes.len()].copy_from_slice(bytes);
        packed[3] = bytes.len() as u8;
        l.midi[write as usize % MIDI_SLOTS].store(u32::from_le_bytes(packed), Relaxed);
        l.midi_write.0.store(write + 1, Release);
        true
    }

    pub fn take_midi_overflow(&self) -> bool {
        self.l().midi_overflow.swap(0, Acquire) != 0
    }

    pub fn drop_midi(&self) {
        let l = self.l();
        l.midi_read.0.store(l.midi_write.0.load(Acquire), Release);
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

fn write_seq(seq: &AtomicU32, write: impl FnOnce()) {
    let odd = seq.load(Relaxed) | 1;
    seq.store(odd, Relaxed);
    fence(Release);
    write();
    seq.store(odd.wrapping_add(1), Release);
}

fn read_seq(seq: &AtomicU32, mut read: impl FnMut()) -> Option<u32> {
    for _ in 0..4 {
        let before = seq.load(Acquire);
        if before & 1 == 1 {
            continue;
        }
        read();
        fence(Acquire);
        if seq.load(Relaxed) == before {
            return Some(before);
        }
    }
    None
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

        for _ in 0..MIDI_SLOTS {
            assert!(plugin.push_midi(&[0x90, 60, 100]));
        }
        assert!(!plugin.push_midi(&[0x80, 60, 0]));
        assert!(app.take_midi_overflow());
        app.drop_midi();
        assert!(!app.take_midi_overflow());
        assert_eq!(app.pop_midi(), None);

        app.set_status("Jiant FM");
        assert_eq!(plugin.status(), "Jiant FM");
        let mut shot = Vec::new();
        assert_eq!(plugin.read_screen(&mut shot), Some(0));
        let pixels: Vec<u16> = (0..SCREEN_PIXELS).map(|i| i as u16).collect();
        app.publish_screen(&pixels);
        assert_eq!(plugin.read_screen(&mut shot), Some(1));
        assert_eq!(shot, pixels);
        app.set_library(["Jiant FM", "Ünïcode"]);
        app.set_current(Some(1));
        assert_eq!(
            plugin.library(),
            Some((1, vec!["Jiant FM".into(), "Ünïcode".into()]))
        );
        assert_eq!(plugin.current(), Some(1));
        let asked = plugin.select_seq();
        plugin.request_select(1);
        assert_eq!((app.select_seq(), app.selected()), (asked + 1, 1));

        let (first, second) = (Token::new(), Token::new());
        assert_eq!(plugin.owner(), None);
        assert!(plugin.claim(first, false));
        assert!(!app.claim(second, false));
        assert!(app.claim(second, true));
        assert_eq!(plugin.owner(), Some(second));
        plugin.release(first);
        app.release(second);
        assert_eq!(plugin.owner(), None);

        plugin.l().version.store(VERSION - 1, Relaxed);
        assert!(Bridge::open_at(&name).is_err());
        let fresh = Bridge::create_at(&name).unwrap();
        Bridge::unlink(&name);
        assert_eq!((fresh.queued(), fresh.status().as_str()), (0, ""));
    }
}
