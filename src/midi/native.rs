use super::{Command, Hub, Port, Ports, Received};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use web_time::Instant;

pub struct Midir {
    input: Option<MidiInput>,
    output: Option<MidiOutput>,
}

impl Ports for Midir {
    type Listening = MidiInputConnection<()>;
    type Sending = MidiOutputConnection;

    fn inputs(&self) -> Vec<Port> {
        #[cfg(target_os = "macos")]
        {
            use core_foundation::runloop::{CFRunLoop, kCFRunLoopDefaultMode};
            // SAFETY: The default mode is a static CoreFoundation string. Poll this thread for CoreMIDI topology changes before scanning both directions.
            CFRunLoop::run_in_mode(
                unsafe { kCFRunLoopDefaultMode },
                std::time::Duration::ZERO,
                false,
            );
        }
        let Some(discovery) = &self.input else {
            return Vec::new();
        };
        discovery
            .ports()
            .iter()
            .map(|port| Port {
                id: port.id(),
                name: discovery.port_name(port).unwrap_or_default(),
            })
            .collect()
    }

    fn outputs(&self) -> Vec<Port> {
        let Some(discovery) = &self.output else {
            return Vec::new();
        };
        discovery
            .ports()
            .iter()
            .filter_map(|port| {
                Some(Port {
                    id: port.id(),
                    name: discovery.port_name(port).ok()?,
                })
            })
            .collect()
    }

    fn listen(&self, port: &Port, mut received: Received) -> Option<Self::Listening> {
        let found = self.input.as_ref()?.find_port_by_id(port.id.clone())?;
        let mut client = MidiInput::new("FM-1 Desktop").ok()?;
        client.ignore(Ignore::None);
        client
            .connect(
                &found,
                "Firmware input",
                move |_, bytes, _| received(bytes),
                (),
            )
            .ok()
    }

    fn open(&self, port: &Port) -> Option<Self::Sending> {
        let found = self.output.as_ref()?.find_port_by_id(port.id.clone())?;
        MidiOutput::new("FM-1 Desktop")
            .ok()?
            .connect(&found, "Link display")
            .ok()
    }

    fn send(sending: &mut Self::Sending, bytes: &[u8]) -> bool {
        sending.send(bytes).is_ok()
    }
}

pub fn run(mut hub: Hub<Midir>, commands: &Receiver<Command>) {
    let ports = Midir {
        input: MidiInput::new("FM-1 Desktop discovery").ok(),
        output: MidiOutput::new("FM-1 Desktop discovery").ok(),
    };
    loop {
        let wait = hub.wake_at().saturating_duration_since(Instant::now());
        match commands.recv_timeout(wait) {
            Ok(command) => {
                if !hub.handle(command) {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if !hub.drain(commands) {
            return;
        }
        hub.turn(&ports);
    }
}
