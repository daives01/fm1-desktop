use crate::{
    firmware,
    link::{Display, Frame, Protocol, Stats, wire},
    session_log,
};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

const SCAN_EVERY: Duration = Duration::from_millis(600);
const MOST_INPUTS: usize = 32;

pub fn is_link(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("vibe fm link") || name.contains("felucca")
}

fn relative(value: u8) -> f32 {
    f32::from(if value >= 64 {
        i16::from(value) - 128
    } else {
        i16::from(value)
    })
}

fn link_button(cc: u8) -> Option<i32> {
    Some(match cc {
        42 => 14,
        43 => 9,
        44 => 11,
        45 => 12,
        46 => 10,
        47 => 19,
        48 => 17,
        49 => 6,
        50 => 13,
        51 => 15,
        52 => 23,
        53 => 21,
        54 => 22,
        56 => 18,
        57 => 20,
        60..=65 => i32::from(cc - 60),
        _ => return None,
    })
}

pub fn translate(bytes: &[u8], from_link: bool) -> Option<firmware::Input> {
    if bytes.first().is_none_or(|b| *b == 0xf0) {
        return None;
    }
    if let [status, cc, value] = *bytes
        && from_link
        && status & 0xf0 == 0xb0
    {
        if let 20..=26 = cc {
            let encoder = [0, 1, 2, 3, 6, 4, 5][usize::from(cc - 20)];
            return Some(firmware::Input::Encoder {
                id: encoder,
                steps: relative(value),
            });
        }
        if let Some(button) = link_button(cc) {
            return Some(firmware::Input::Button {
                id: button,
                down: value >= 64,
            });
        }
    }
    Some(firmware::Input::midi(bytes))
}

pub struct Controls {
    pub events: SyncSender<firmware::Input>,
    pub panic: Arc<AtomicBool>,
}

impl Controls {
    fn deliver(&self, event: firmware::Input) {
        if self.events.try_send(event).is_err() {
            self.panic.store(true, Ordering::Relaxed);
        }
    }
}

type Route = Arc<Mutex<Option<Controls>>>;

enum Command {
    Frame(Frame),
    Mirror(bool),
    Reply(Arc<str>, wire::Reply),
    Stop,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub link: Option<String>,
    pub protocol: Option<Protocol>,
    pub stats: Stats,
}

pub struct Midi {
    commands: Sender<Command>,
    route: Route,
    status: Arc<Mutex<Status>>,
    worker: Option<JoinHandle<()>>,
}

impl Midi {
    pub fn start() -> Self {
        let (commands, received) = channel();
        let route = Route::default();
        let status = Arc::new(Mutex::new(Status::default()));
        let mut hub = Hub {
            commands: commands.clone(),
            route: route.clone(),
            status: status.clone(),
            inputs: Vec::new(),
            output: None,
            display: Display::default(),
            mirror: false,
            reported: None,
        };
        let worker = std::thread::Builder::new()
            .name("midi".into())
            .spawn(move || hub.run(&received))
            .expect("the MIDI thread starts");
        Self {
            commands,
            route,
            status,
            worker: Some(worker),
        }
    }

    pub fn route(&self, controls: Option<Controls>) {
        *self.route.lock().unwrap() = controls;
    }

    pub fn mirror(&self, on: bool) {
        let _ = self.commands.send(Command::Mirror(on));
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    pub fn display_sink(&self) -> impl Fn(Frame) + Send + 'static {
        let commands = self.commands.clone();
        move |frame| {
            let _ = commands.send(Command::Frame(frame));
        }
    }
}

impl Drop for Midi {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Input {
    id: String,
    name: Arc<str>,
    _connection: MidiInputConnection<()>,
}

struct Output {
    id: String,
    name: Arc<str>,
    connection: MidiOutputConnection,
}

struct Hub {
    commands: Sender<Command>,
    route: Route,
    status: Arc<Mutex<Status>>,
    inputs: Vec<Input>,
    output: Option<Output>,
    display: Display,
    mirror: bool,
    reported: Option<Protocol>,
}

impl Hub {
    fn run(&mut self, commands: &Receiver<Command>) {
        let discovery_in = MidiInput::new("FM-1 Desktop discovery").ok();
        let discovery_out = MidiOutput::new("FM-1 Desktop discovery").ok();
        let mut scan_at = Instant::now();
        loop {
            let now = Instant::now();
            let wake = self
                .output
                .as_ref()
                .and(self.display.deadline())
                .map_or(scan_at, |deadline| deadline.min(scan_at));
            match commands.recv_timeout(wake.saturating_duration_since(now)) {
                Ok(command) => {
                    if !self.handle(command) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            while let Ok(command) = commands.try_recv() {
                if !self.handle(command) {
                    return;
                }
            }
            let now = Instant::now();
            if now >= scan_at {
                scan_at = now + SCAN_EVERY;
                if let Some(discovery) = &discovery_in {
                    self.scan_inputs(discovery);
                }
                if let Some(discovery) = &discovery_out {
                    self.scan_output(discovery);
                }
            }
            self.send(now);
            self.publish();
        }
    }

    fn handle(&mut self, command: Command) -> bool {
        let now = Instant::now();
        match command {
            Command::Frame(frame) => self.display.frame(frame, now),
            Command::Mirror(on) => {
                self.mirror = on;
                if !on {
                    self.output = None;
                }
            }
            Command::Reply(source, reply) => {
                if self.output.as_ref().is_some_and(|out| out.name == source) {
                    self.display.receive(reply, now);
                }
            }
            Command::Stop => return false,
        }
        true
    }

    fn send(&mut self, now: Instant) {
        let Some(output) = &mut self.output else {
            return;
        };
        while let Some(message) = self.display.poll(now) {
            if output.connection.send(&message).is_err() {
                session_log::write(format_args!("Link output closed: {}", output.name));
                self.output = None;
                return;
            }
        }
    }

    fn publish(&mut self) {
        let protocol = self.output.as_ref().map(|_| self.display.protocol());
        if protocol != self.reported && protocol != Some(Protocol::Probing) {
            if let Some(protocol) = protocol {
                session_log::write(format_args!("Link display protocol: {protocol:?}"));
            }
            self.reported = protocol;
        }
        *self.status.lock().unwrap() = Status {
            link: self.output.as_ref().map(|out| out.name.to_string()),
            protocol,
            stats: self.display.stats(),
        };
    }

    fn scan_inputs(&mut self, discovery: &MidiInput) {
        let ports = discovery.ports();
        let before = self.inputs.len();
        self.inputs
            .retain(|input| ports.iter().any(|port| port.id() == input.id));
        if self.inputs.len() != before
            && let Some(controls) = self.route.lock().unwrap().as_ref()
        {
            controls.panic.store(true, Ordering::Relaxed);
        }
        for port in ports.into_iter().take(MOST_INPUTS) {
            let id = port.id();
            if self.inputs.iter().any(|input| input.id == id) {
                continue;
            }
            let Ok(mut client) = MidiInput::new("FM-1 Desktop") else {
                continue;
            };
            client.ignore(Ignore::None);
            let name: Arc<str> = discovery.port_name(&port).unwrap_or_default().into();
            let link = is_link(&name);
            let source = name.clone();
            let commands = self.commands.clone();
            let route = self.route.clone();
            let received = move |_: u64, bytes: &[u8], _: &mut ()| {
                if link && let Some(reply) = wire::parse(bytes) {
                    let _ = commands.send(Command::Reply(source.clone(), reply));
                } else if let Some(event) = translate(bytes, link)
                    && let Some(controls) = route.lock().unwrap().as_ref()
                {
                    controls.deliver(event);
                }
            };
            if let Ok(connection) = client.connect(&port, "Firmware input", received, ()) {
                self.inputs.push(Input {
                    id,
                    name,
                    _connection: connection,
                });
            }
        }
    }

    fn scan_output(&mut self, discovery: &MidiOutput) {
        let ports = discovery.ports();
        let listened = |name: &str| {
            self.inputs
                .iter()
                .filter(|input| &*input.name == name)
                .count()
                == 1
        };
        if self.output.as_ref().is_some_and(|out| {
            !ports.iter().any(|port| port.id() == out.id) || !listened(&out.name)
        }) {
            self.output = None;
        }
        if !self.mirror || self.output.is_some() {
            return;
        }
        let Some((port, name)) = ports.into_iter().find_map(|port| {
            let name = discovery.port_name(&port).ok()?;
            (is_link(&name) && listened(&name)).then_some((port, name))
        }) else {
            return;
        };
        let Ok(client) = MidiOutput::new("FM-1 Desktop") else {
            return;
        };
        if let Ok(connection) = client.connect(&port, "Link display") {
            session_log::write(format_args!("Link connected: {name}"));
            self.display.reconnect();
            self.output = Some(Output {
                id: port.id(),
                name: name.into(),
                connection,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firmware::Input;

    #[test]
    fn link_controls_become_firmware_controls() {
        let encoder = |id, steps| Some(Input::Encoder { id, steps });
        let button = |id, down| Some(Input::Button { id, down });
        assert_eq!(translate(&[0xb0, 20, 127], true), encoder(0, -1.));
        assert_eq!(translate(&[0xb0, 24, 3], true), encoder(6, 3.));
        assert_eq!(translate(&[0xb0, 52, 127], true), button(23, true));
        assert_eq!(translate(&[0xb0, 61, 0], true), button(1, false));
        assert_eq!(
            translate(&[0xb0, 20, 1], false),
            Some(Input::Midi([0xb0, 20, 1]))
        );
        assert!(translate(&[0xf0, 0x7d, 0xf7], true).is_none());
        assert!(translate(&[], false).is_none());
    }
}
