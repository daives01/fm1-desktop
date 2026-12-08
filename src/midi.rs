use crate::{
    diag::{Diag, Event},
    firmware,
    link::{Mirror, Protocol, Stats, Stream, wire},
    session_log,
};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::JoinHandle;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, SyncSender, TryRecvError, channel},
    },
    time::Duration,
};

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod web;

pub struct Port {
    pub id: String,
    pub name: String,
}

pub type Received = Box<dyn FnMut(&[u8]) + Send>;

pub trait Ports {
    type Listening;
    type Sending;
    fn inputs(&self) -> Vec<Port>;
    fn outputs(&self) -> Vec<Port>;
    fn listen(&self, port: &Port, received: Received) -> Option<Self::Listening>;
    fn open(&self, port: &Port) -> Option<Self::Sending>;
    fn send(sending: &mut Self::Sending, bytes: &[u8]) -> bool;
}
use web_time::Instant;

const SCAN_EVERY: Duration = Duration::from_millis(600);
const MOST_INPUTS: usize = 32;
const LINK_EVERY: Duration = Duration::from_secs(1);

pub fn is_link(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["sloop desktop", "felucca"]
        .iter()
        .any(|known| name.contains(known))
}

pub fn translate(bytes: &[u8], from_link: bool) -> Option<firmware::Input> {
    match bytes.first()? {
        0xf0 if from_link => wire::read_panel(bytes),
        0xf0 => None,
        _ => Some(firmware::Input::midi(bytes)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Echo {
    Turn(usize, i32),
    Button(i32, bool),
    Key(i32, bool),
    Master(u8),
    Reset,
}

pub fn echo(input: firmware::Input) -> Option<Echo> {
    use firmware::Input;
    match input {
        Input::Encoder { id, steps } => Some(Echo::Turn(usize::try_from(id).ok()?, steps as i32)),
        Input::Button { id, down } => Some(Echo::Button(id, down)),
        Input::Key { id, down, .. } => Some(Echo::Key(id, down)),
        Input::Master(value) => Some(Echo::Master(value)),
        Input::Midi(_) => None,
    }
}

type Wake = Box<dyn Fn() + Send>;

#[derive(Clone, Default)]
struct Echoes {
    queue: Arc<Mutex<Vec<Echo>>>,
    wake: Arc<Mutex<Option<Wake>>>,
}

impl Echoes {
    fn send(&self, echo: Echo) {
        self.queue.lock().unwrap().push(echo);
        if let Some(wake) = &*self.wake.lock().unwrap() {
            wake();
        }
    }
}

pub struct Controls {
    pub events: SyncSender<firmware::Input>,
    pub panic: Arc<AtomicBool>,
}

impl Controls {
    pub fn deliver(&self, event: firmware::Input) {
        if self.events.try_send(event).is_err() {
            self.panic.store(true, Ordering::Relaxed);
        }
    }
}

type Route = Arc<Mutex<Option<Controls>>>;

enum Command {
    Show(Mirror),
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
    hosted: Arc<AtomicBool>,
    echoes: Echoes,
    status: Arc<Mutex<Status>>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<JoinHandle<()>>,
}

impl Midi {
    pub fn start(diag: Diag) -> Self {
        let (commands, received) = channel();
        let route = Route::default();
        let hosted = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status::default()));
        let echoes = Echoes::default();
        let hub = Hub {
            commands: commands.clone(),
            route: route.clone(),
            hosted: hosted.clone(),
            echoes: echoes.clone(),
            status: status.clone(),
            inputs: Vec::new(),
            output: None,
            stream: Stream::default(),
            mirror: false,
            live: false,
            reported: None,
            diag,
            traced: None,
            scan_at: Instant::now(),
        };
        #[cfg(not(target_arch = "wasm32"))]
        let worker = std::thread::Builder::new()
            .name("midi".into())
            .spawn(move || native::run(hub, &received))
            .expect("the MIDI thread starts");
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(web::run(hub, received));
        Self {
            commands,
            route,
            hosted,
            echoes,
            status,
            #[cfg(not(target_arch = "wasm32"))]
            worker: Some(worker),
        }
    }

    pub fn route(&self, controls: Option<Controls>) {
        *self.route.lock().unwrap() = controls;
    }

    pub fn hosted(&self, on: bool) {
        self.hosted.store(on, Ordering::Relaxed);
    }

    pub fn on_echo(&self, wake: impl Fn() + Send + 'static) {
        *self.echoes.wake.lock().unwrap() = Some(Box::new(wake));
    }

    pub fn echoes(&self) -> Vec<Echo> {
        std::mem::take(&mut *self.echoes.queue.lock().unwrap())
    }

    pub fn mirror(&self, on: bool) {
        let _ = self.commands.send(Command::Mirror(on));
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    pub fn display_sink(&self) -> impl Fn(Mirror) + Send + 'static {
        let commands = self.commands.clone();
        move |mirror| {
            let _ = commands.send(Command::Show(mirror));
        }
    }
}

impl Drop for Midi {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Input<P: Ports> {
    id: String,
    name: Arc<str>,
    _listening: P::Listening,
}

struct Output<P: Ports> {
    id: String,
    name: Arc<str>,
    sending: P::Sending,
}

struct Hub<P: Ports> {
    commands: Sender<Command>,
    route: Route,
    hosted: Arc<AtomicBool>,
    echoes: Echoes,
    status: Arc<Mutex<Status>>,
    inputs: Vec<Input<P>>,
    output: Option<Output<P>>,
    stream: Stream,
    mirror: bool,
    live: bool,
    reported: Option<Protocol>,
    diag: Diag,
    traced: Option<(Instant, Status)>,
    scan_at: Instant,
}

impl<P: Ports> Hub<P> {
    fn wake_at(&self) -> Instant {
        self.output
            .as_ref()
            .and(self.stream.deadline())
            .map_or(self.scan_at, |deadline| deadline.min(self.scan_at))
    }

    fn drain(&mut self, commands: &Receiver<Command>) -> bool {
        loop {
            match commands.try_recv() {
                Ok(command) => {
                    if !self.handle(command) {
                        return false;
                    }
                }
                Err(TryRecvError::Disconnected) => return false,
                Err(TryRecvError::Empty) => return true,
            }
        }
    }

    fn turn(&mut self, ports: &P) {
        let now = Instant::now();
        if now >= self.scan_at {
            self.scan_at = now + SCAN_EVERY;
            self.scan_inputs(ports);
            self.scan_output(ports);
        }
        self.send(now);
        self.publish();
    }

    fn handle(&mut self, command: Command) -> bool {
        let now = Instant::now();
        match command {
            Command::Show(Mirror::Frame(frame)) => {
                self.stream.frame(frame, now);
                if !self.live {
                    self.live = true;
                    self.scan_at = now;
                }
            }
            Command::Show(Mirror::Gone) => {
                self.live = false;
                self.output = None;
            }
            Command::Show(Mirror::Leds(leds)) => self.stream.leds(leds),
            Command::Mirror(on) => {
                self.mirror = on;
                if !on {
                    self.output = None;
                }
            }
            Command::Reply(source, reply) => {
                if self.output.as_ref().is_some_and(|out| out.name == source) {
                    self.stream.receive(reply, now);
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
        while let Some(message) = self.stream.poll(now) {
            if !P::send(&mut output.sending, &message) {
                session_log::write(format_args!("Link output closed: {}", output.name));
                self.output = None;
                return;
            }
        }
    }

    fn publish(&mut self) {
        let protocol = self.output.as_ref().map(|_| self.stream.protocol());
        if protocol != self.reported && protocol != Some(Protocol::Probing) {
            if let Some(protocol) = protocol {
                session_log::write(format_args!("Link display protocol: {protocol:?}"));
            }
            self.reported = protocol;
        }
        let status = Status {
            link: self.output.as_ref().map(|out| out.name.to_string()),
            protocol,
            stats: self.stream.stats(),
        };
        if self.diag.on() {
            self.trace(&status);
        }
        *self.status.lock().unwrap() = status;
    }

    fn trace(&mut self, status: &Status) {
        let now = Instant::now();
        let due = self.traced.as_ref().is_none_or(|(at, last)| {
            last.link != status.link
                || last.protocol != status.protocol
                || (last.stats != status.stats && now >= *at + LINK_EVERY)
        });
        if due {
            self.diag.emit(Event::Link {
                device: status.link.as_deref(),
                protocol: status.protocol,
                stats: &status.stats,
            });
            self.traced = Some((now, status.clone()));
        }
    }

    fn scan_inputs(&mut self, ports: &P) {
        let found = ports.inputs();
        let before = self.inputs.len();
        self.inputs
            .retain(|input| found.iter().any(|port| port.id == input.id));
        if self.inputs.len() != before {
            if let Some(controls) = self.route.lock().unwrap().as_ref() {
                controls.panic.store(true, Ordering::Relaxed);
            }
            self.echoes.send(Echo::Reset);
        }
        for port in found.into_iter().take(MOST_INPUTS) {
            if self.inputs.iter().any(|input| input.id == port.id) {
                continue;
            }
            let name: Arc<str> = port.name.as_str().into();
            let link = is_link(&name);
            let source = name.clone();
            let commands = self.commands.clone();
            let route = self.route.clone();
            let hosted = self.hosted.clone();
            let echoes = self.echoes.clone();
            let received = move |bytes: &[u8]| {
                if link && let Some(reply) = wire::parse(bytes) {
                    let _ = commands.send(Command::Reply(source.clone(), reply));
                } else if let Some(event) = translate(bytes, link)
                    && !(hosted.load(Ordering::Relaxed)
                        && matches!(event, firmware::Input::Midi(_)))
                {
                    if let Some(controls) = route.lock().unwrap().as_ref() {
                        controls.deliver(event);
                    }
                    if let Some(echo) = echo(event) {
                        echoes.send(echo);
                    }
                }
            };
            if let Some(listening) = ports.listen(&port, Box::new(received)) {
                self.inputs.push(Input {
                    id: port.id,
                    name,
                    _listening: listening,
                });
            }
        }
    }

    fn scan_output(&mut self, ports: &P) {
        let found = ports.outputs();
        let listened = |name: &str| {
            self.inputs
                .iter()
                .filter(|input| &*input.name == name)
                .count()
                == 1
        };
        if self
            .output
            .as_ref()
            .is_some_and(|out| !found.iter().any(|port| port.id == out.id) || !listened(&out.name))
        {
            self.output = None;
        }
        if !self.mirror || !self.live || self.output.is_some() {
            return;
        }
        let Some(port) = found
            .into_iter()
            .find(|port| is_link(&port.name) && listened(&port.name))
        else {
            return;
        };
        if let Some(sending) = ports.open(&port) {
            session_log::write(format_args!("Link connected: {}", port.name));
            self.stream.reconnect();
            self.output = Some(Output {
                id: port.id,
                name: port.name.into(),
                sending,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firmware::{Input, matrix::VELOCITY};

    #[test]
    fn an_fm1_panel_and_other_midi_become_firmware_input() {
        let panel =
            |cmd: u8, a: u8, b: u8| translate(&[0xf0, 0x7d, 0x56, 0x4c, cmd, a, b, 0xf7], true);
        let key = |id, down| {
            Some(Input::Key {
                id,
                down,
                velocity: VELOCITY,
            })
        };
        assert_eq!(panel(0x10, 14 + 3, 1), key(3, true));
        assert_eq!(panel(0x10, 14 + 3, 0), key(3, false));
        assert_eq!(
            panel(0x10, 0, 1),
            Some(Input::Button { id: 7, down: true }),
            "OCT-"
        );
        assert_eq!(
            panel(0x11, 1, 126),
            Some(Input::Encoder { id: 5, steps: -2. }),
            "ALGORITHM"
        );
        assert_eq!(panel(0x12, 90, 0), None, "MASTER is one byte");
        assert_eq!(
            translate(&[0xf0, 0x7d, 0x56, 0x4c, 0x12, 90, 0xf7], true),
            Some(Input::Master(90))
        );
        assert_eq!(panel(0x10, 41, 1), None);
        assert_eq!(
            translate(&[0xf0, 0x7d, 0x56, 0x4c, 0x10, 3, 1, 0xf7], false),
            None,
            "only an FM-1 has a panel"
        );
        for plain in [[0x90, 60, 100], [0x9f, 17, 127], [0xb0, 20, 1]] {
            assert_eq!(translate(&plain, true), Some(Input::Midi(plain)));
        }
        assert!(translate(&[0xf0, 0x7d, 0xf7], true).is_none());
        assert!(translate(&[], false).is_none());
        assert!(is_link("SLOOP Desktop"));
        assert!(is_link("Felucca"));
        assert!(!is_link("IAC Driver Bus 1"));
    }
}
