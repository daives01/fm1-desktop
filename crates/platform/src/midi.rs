use super::{checked, copy, input, output};
use core_foundation::runloop::{CFRunLoop, kCFRunLoopDefaultMode};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    time::Duration,
};

struct Packet {
    source: Arc<str>,
    len: usize,
    data: [u8; 64],
}

struct Listener {
    id: String,
    name: Arc<str>,
    _port: MidiInputConnection<()>,
}

struct Sender {
    id: String,
    name: String,
    port: MidiOutputConnection,
}

struct Ports {
    inputs: MidiInput,
    outputs: MidiOutput,
    listeners: Vec<Listener>,
    sending: Option<Sender>,
    tx: SyncSender<Packet>,
    rx: Receiver<Packet>,
    overflow: Arc<AtomicBool>,
    generation: u64,
}

thread_local! {
    static MIDI: RefCell<Option<Ports>> = const { RefCell::new(None) };
}

#[unsafe(no_mangle)]
extern "C" fn fm1_midi_open() -> i32 {
    checked(|| {
        let (tx, rx) = sync_channel(1024);
        MIDI.set(Some(Ports {
            inputs: MidiInput::new("FM-1 Desktop discovery").map_err(|e| e.to_string())?,
            outputs: MidiOutput::new("FM-1 Desktop discovery").map_err(|e| e.to_string())?,
            listeners: Vec::new(),
            sending: None,
            tx,
            rx,
            overflow: Arc::default(),
            generation: 0,
        }));
        Ok(())
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_midi_close() {
    MIDI.set(None);
}

impl Ports {
    fn scan(&mut self, mirror: bool, filter: &str) {
        // SAFETY: the default mode is a static CF string. Poll the scanning thread for CoreMIDI topology changes.
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, Duration::ZERO, false);
        let inputs = self.inputs.ports();
        let count = self.listeners.len();
        self.listeners
            .retain(|l| inputs.iter().any(|p| p.id() == l.id));
        if count != self.listeners.len() {
            self.overflow.store(true, Relaxed);
        }
        for p in inputs.into_iter().take(32) {
            let id = p.id();
            if self.listeners.iter().any(|l| l.id == id) {
                continue;
            }
            let Ok(mut client) = MidiInput::new("FM-1 Desktop") else {
                continue;
            };
            client.ignore(Ignore::None);
            let name: Arc<str> = self.inputs.port_name(&p).unwrap_or_default().into();
            let source = name.clone();
            let tx = self.tx.clone();
            let overflow = self.overflow.clone();
            let receive = move |_: u64, bytes: &[u8], _: &mut ()| {
                if bytes.is_empty() || bytes.len() > 64 {
                    return;
                }
                let mut data = [0; 64];
                let len = copy(bytes, &mut data);
                if tx
                    .try_send(Packet {
                        source: source.clone(),
                        len,
                        data,
                    })
                    .is_err()
                {
                    overflow.store(true, Relaxed);
                }
            };
            if let Ok(port) = client.connect(&p, "Firmware input", receive, ()) {
                self.listeners.push(Listener {
                    id,
                    name,
                    _port: port,
                });
            }
        }
        let outputs = self.outputs.ports();
        let paired = |name: &str| self.listeners.iter().filter(|l| &*l.name == name).count() == 1;
        if !mirror
            || self
                .sending
                .as_ref()
                .is_some_and(|s| !paired(&s.name) || !outputs.iter().any(|p| p.id() == s.id))
        {
            self.sending = None;
        }
        if !mirror || self.sending.is_some() {
            return;
        }
        for p in outputs {
            let Ok(name) = self.outputs.port_name(&p) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if !(lower.contains("sloop desktop") || lower.contains("felucca"))
                || !name.contains(filter)
                || !paired(&name)
            {
                continue;
            }
            let Ok(client) = MidiOutput::new("FM-1 Desktop") else {
                continue;
            };
            if let Ok(port) = client.connect(&p, "Link display") {
                self.sending = Some(Sender {
                    id: p.id(),
                    name,
                    port,
                });
                self.generation += 1;
                break;
            }
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn fm1_midi_scan(
    mirror: u8,
    filter: *const u8,
    size: usize,
    dst: *mut u8,
    len: usize,
) -> u64 {
    MIDI.with_borrow_mut(|state| {
        let Some(ports) = state else { return 0 };
        ports.scan(
            mirror != 0,
            std::str::from_utf8(input(filter, size)).unwrap_or_default(),
        );
        let Some(sender) = &ports.sending else {
            return 0;
        };
        copy(sender.name.as_bytes(), output(dst, len));
        ports.generation
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_midi_read(dst: *mut u8, len: usize) -> i32 {
    MIDI.with_borrow(|state| {
        let Some(p) = state else { return 0 };
        if p.overflow.swap(false, Relaxed) {
            while p.rx.try_recv().is_ok() {}
            return -1;
        }
        let Ok(packet) = p.rx.try_recv() else {
            return 0;
        };
        let linked = p.sending.as_ref().is_some_and(|s| s.name == *packet.source);
        let n = copy(&packet.data[..packet.len], output(dst, len));
        (n as i32) | if linked { 256 } else { 0 }
    })
}

#[unsafe(no_mangle)]
extern "C" fn fm1_midi_send(src: *const u8, len: usize) -> u8 {
    MIDI.with_borrow_mut(|state| {
        let Some(p) = state else { return 0 };
        let Some(sender) = &mut p.sending else {
            return 0;
        };
        if sender.port.send(input(src, len)).is_err() {
            p.sending = None;
            return 0;
        }
        1
    })
}
