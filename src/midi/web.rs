use super::{Command, Hub, Port, Ports, Received};
use crate::web::sleep;
use js_sys::{Map, Uint8Array};
use std::{sync::mpsc::Receiver, time::Duration};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{MidiAccess, MidiInput, MidiMessageEvent, MidiOptions, MidiOutput};
use web_time::Instant;

const POLL: Duration = Duration::from_millis(8);

pub struct WebMidi(Option<MidiAccess>);

pub struct Listening {
    input: MidiInput,
    _received: Closure<dyn FnMut(MidiMessageEvent)>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.input.set_onmidimessage(None);
    }
}

fn ports<T: JsCast>(map: Option<JsValue>) -> Vec<T> {
    let mut found = Vec::new();
    if let Some(map) = map {
        map.unchecked_into::<Map>()
            .for_each(&mut |port, _| found.push(port.unchecked_into()));
    }
    found
}

impl WebMidi {
    fn inputs(&self) -> Vec<MidiInput> {
        ports(self.0.as_ref().map(|access| access.inputs().into()))
    }

    fn outputs(&self) -> Vec<MidiOutput> {
        ports(self.0.as_ref().map(|access| access.outputs().into()))
    }
}

impl Ports for WebMidi {
    type Listening = Listening;
    type Sending = MidiOutput;

    fn inputs(&self) -> Vec<Port> {
        WebMidi::inputs(self)
            .iter()
            .map(|port| Port {
                id: port.id(),
                name: port.name().unwrap_or_default(),
            })
            .collect()
    }

    fn outputs(&self) -> Vec<Port> {
        WebMidi::outputs(self)
            .iter()
            .map(|port| Port {
                id: port.id(),
                name: port.name().unwrap_or_default(),
            })
            .collect()
    }

    fn listen(&self, port: &Port, mut received: Received) -> Option<Listening> {
        let input = WebMidi::inputs(self)
            .into_iter()
            .find(|input| input.id() == port.id)?;
        let closure =
            Closure::<dyn FnMut(MidiMessageEvent)>::new(move |event: MidiMessageEvent| {
                if let Ok(bytes) = event.data() {
                    received(&bytes);
                }
            });
        input.set_onmidimessage(Some(closure.as_ref().unchecked_ref()));
        Some(Listening {
            input,
            _received: closure,
        })
    }

    fn open(&self, port: &Port) -> Option<MidiOutput> {
        WebMidi::outputs(self)
            .into_iter()
            .find(|output| output.id() == port.id)
    }

    fn send(sending: &mut MidiOutput, bytes: &[u8]) -> bool {
        sending.send(&Uint8Array::from(bytes)).is_ok()
    }
}

async fn access() -> Option<MidiAccess> {
    let navigator = web_sys::window()?.navigator();
    for sysex in [true, false] {
        let options = MidiOptions::new();
        options.set_sysex(sysex);
        if let Ok(promise) = navigator.request_midi_access_with_options(&options)
            && let Ok(access) = JsFuture::from(promise).await
        {
            return Some(access.unchecked_into());
        }
    }
    None
}

pub async fn run(mut hub: Hub<WebMidi>, commands: Receiver<Command>) {
    let ports = WebMidi(access().await);
    while hub.drain(&commands) {
        hub.turn(&ports);
        sleep(
            hub.wake_at()
                .saturating_duration_since(Instant::now())
                .min(POLL),
        )
        .await;
    }
}
