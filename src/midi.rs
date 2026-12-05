use crate::{
    firmware::Event,
    mirror::{ACK, Sender},
};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

fn is_link(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("vibe fm link") || name.contains("felucca")
}

fn map(bytes: &[u8], link: bool) -> Option<Event> {
    if bytes.first().is_none_or(|b| *b == 0xf0) {
        return None;
    }
    if let [status, cc, value] = *bytes
        && link
        && status & 0xf0 == 0xb0
    {
        let id = match cc {
            20..=26 => {
                return Some(Event(
                    4,
                    [0, 1, 2, 3, 6, 4, 5][(cc - 20) as usize],
                    0,
                    (if value >= 64 {
                        i16::from(value) - 128
                    } else {
                        i16::from(value)
                    }) as f32,
                    0,
                ));
            }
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
            _ => return Some(Event::midi(bytes)),
        };
        return Some(Event(3, id, i32::from(value >= 64), 0., 0));
    }
    Some(Event::midi(bytes))
}

pub fn run(
    events: SyncSender<Event>,
    picture: Arc<Mutex<Option<Arc<Vec<u16>>>>>,
    stop: Arc<AtomicBool>,
    mirror_on: Arc<AtomicBool>,
    overflow: Arc<AtomicBool>,
    preferred: Option<String>,
) {
    let (ack_tx, ack_rx) = sync_channel(16);
    let mut inputs: Vec<(String, String, MidiInputConnection<()>)> = Vec::new();
    struct Output {
        id: String,
        name: String,
        connection: MidiOutputConnection,
        sender: Sender,
        latest: Option<Arc<Vec<u16>>>,
        sent: Option<Instant>,
    }
    let mut output: Option<Output> = None;
    let trace = std::env::var_os("FM1_LINK_TRACE").is_some();
    let mut scan = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now >= scan {
            scan = now + Duration::from_millis(600);
            if let Ok(input) = MidiInput::new("FM-1 Desktop discovery") {
                let ports = input.ports();
                let prior = inputs.len();
                inputs.retain(|(id, _, _)| ports.iter().any(|p| p.id() == *id));
                if prior != inputs.len() {
                    overflow.store(true, Ordering::Relaxed);
                }
                for port in ports.into_iter().take(32) {
                    let name = input.port_name(&port).unwrap_or_default();
                    let endpoint = Arc::new(name.clone());
                    let link = is_link(&name);
                    let id = port.id();
                    if inputs.iter().any(|(old, _, _)| *old == id) {
                        continue;
                    }
                    let Ok(mut client) = MidiInput::new("FM-1 Desktop") else {
                        continue;
                    };
                    client.ignore(Ignore::None);
                    let tx = events.clone();
                    let ack = ack_tx.clone();
                    let overload = overflow.clone();
                    if let Ok(conn) = client.connect(
                        &port,
                        "Firmware input",
                        move |_, bytes, _| {
                            if link && bytes == ACK {
                                let _ = ack.try_send(endpoint.clone());
                            } else if let Some(ev) = map(bytes, link)
                                && tx.try_send(ev).is_err()
                            {
                                overload.store(true, Ordering::Relaxed);
                            }
                        },
                        (),
                    ) {
                        inputs.push((id, name, conn));
                    }
                }
            }
            if mirror_on.load(Ordering::Relaxed)
                && let Ok(client) = MidiOutput::new("FM-1 Desktop")
            {
                let ports = client.ports();
                if output.as_ref().is_some_and(|out| {
                    !ports.iter().any(|p| p.id() == out.id)
                        || inputs
                            .iter()
                            .filter(|(_, name, _)| name == &out.name)
                            .count()
                            != 1
                }) {
                    output = None;
                }
                if output.is_none() {
                    let candidate = ports.into_iter().find_map(|port| {
                        let name = client.port_name(&port).ok()?;
                        (is_link(&name)
                            && preferred
                                .as_ref()
                                .is_none_or(|preferred| preferred == &name)
                            && inputs.iter().filter(|(_, input, _)| input == &name).count() == 1)
                            .then_some((port, name))
                    });
                    if let Some((port, name)) = candidate {
                        let id = port.id();
                        if let Ok(connection) = client.connect(&port, "Link display") {
                            while ack_rx.try_recv().is_ok() {}
                            if trace {
                                eprintln!("Link connected: {name}");
                            }
                            output = Some(Output {
                                id,
                                name,
                                connection,
                                sender: Sender::new(now, true),
                                latest: None,
                                sent: None,
                            });
                        }
                    }
                }
            }
        }
        if !mirror_on.load(Ordering::Relaxed) {
            output = None;
        }
        if let Some(out) = &mut output {
            while let Ok(source) = ack_rx.try_recv() {
                if *source == out.name && out.sender.acknowledge(now) {
                    if let Some(sent) = out.sent.take()
                        && trace
                    {
                        eprintln!(
                            "Link ACK {:.3} ms",
                            now.duration_since(sent).as_secs_f64() * 1000.
                        );
                    }
                }
            }
            if let Some(newest) = picture.lock().unwrap().as_ref().cloned()
                && out
                    .latest
                    .as_ref()
                    .is_none_or(|old| !Arc::ptr_eq(old, &newest))
            {
                out.sender
                    .update(out.latest.as_ref().map(|pixels| pixels.as_slice()), &newest);
                out.latest = Some(newest);
            }
            if let Some(frame) = &out.latest
                && out.sender.wants_poll(now)
                && let Some(packet) = out.sender.next(frame, now)
            {
                if trace {
                    if out.sent.is_some() {
                        eprintln!("Link resumed after ACK timeout");
                    }
                    eprintln!("Link send {} bytes", packet.len());
                }
                out.sent = Some(now);
                if out.connection.send(&packet).is_err() {
                    output = None;
                }
            }
        } else {
            while ack_rx.try_recv().is_ok() {}
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use midir::os::unix::{VirtualInput, VirtualOutput};

    #[test]
    #[ignore = "requires CoreMIDI access in a macOS desktop session"]
    fn virtual_coremidi_controls_stay_live_while_display_waits_for_ack() -> anyhow::Result<()> {
        let name = format!("VIBE FM Link Virtual {}", std::process::id());
        let (packets, received) = sync_channel(8);
        let mut input = MidiInput::new(&name)?;
        input.ignore(Ignore::None);
        let _display = input
            .create_virtual(
                &name,
                move |_, data, _| {
                    let _ = packets.try_send(data.to_vec());
                },
                (),
            )
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let mut control = MidiOutput::new(&name)?
            .create_virtual(&name)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        let (events, input_events) = sync_channel(16);
        let picture = Arc::new(Mutex::new(Some(Arc::new(vec![
            0xf800;
            crate::mirror::PIXELS
        ]))));
        let stop = Arc::new(AtomicBool::new(false));
        let mirroring = Arc::new(AtomicBool::new(true));
        let overflow = Arc::new(AtomicBool::new(false));

        std::thread::scope(|scope| {
            let worker_stop = stop.clone();
            scope.spawn(move || {
                run(
                    events,
                    picture,
                    worker_stop,
                    mirroring,
                    overflow,
                    Some(name),
                )
            });
            struct Stop(Arc<AtomicBool>);
            impl Drop for Stop {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::Relaxed);
                }
            }
            let _stop = Stop(stop);
            let packet = received.recv_timeout(Duration::from_secs(3))?;
            assert!(packet.starts_with(&[0xf0, 0x7d, 0x56, 0x4c, 0x02]));
            assert!(packet.len() <= crate::mirror::CAP);
            control.send(&[0xb0, 20, 127])?;
            let event = input_events.recv_timeout(Duration::from_millis(200))?;
            assert!(matches!(event, Event(4, 0, 0, -1.0, 0)));
            assert!(received.try_recv().is_err());
            control.send(ACK)?;
            let next = received.recv_timeout(Duration::from_millis(200))?;
            assert_ne!(packet, next);
            Ok(())
        })
    }
}
