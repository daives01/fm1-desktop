use crate::firmware::Input;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};

const ACTIONS: [&str; 6] = ["key", "button", "encoder", "midi", "note", "master"];

pub fn input_json(input: Input) -> Value {
    match input {
        Input::Key { id, down, velocity } => {
            json!({ "key": id, "down": down, "velocity": velocity })
        }
        Input::Button { id, down } => json!({ "button": id, "down": down }),
        Input::Encoder { id, steps } => json!({ "encoder": id, "steps": steps }),
        Input::Midi(bytes) => json!({ "midi": bytes }),
        Input::Master(value) => json!({ "master": value }),
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Script(pub Vec<(f64, Input)>);

impl Script {
    pub fn parse(text: &str) -> Result<Self> {
        let entries: Vec<Value> = serde_json::from_str(text).context("A script is a JSON array")?;
        let mut timed = Vec::new();
        for (n, entry) in entries.iter().enumerate() {
            let entry = entry
                .as_object()
                .context("Each script entry is an object")?;
            timed.extend(timed_inputs(entry).with_context(|| format!("Script entry {n}"))?);
        }
        timed.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(Self(timed))
    }
}

fn timed_inputs(entry: &Map<String, Value>) -> Result<Vec<(f64, Input)>> {
    let at = number(entry, "at")?.unwrap_or(0.);
    ensure!(at >= 0., "\"at\" is seconds from boot");
    let held = number(entry, "for")?;
    let actions: Vec<&str> = ACTIONS
        .into_iter()
        .filter(|a| entry.contains_key(*a))
        .collect();
    let [action] = actions[..] else {
        bail!("Name exactly one of {}", ACTIONS.join(", "));
    };
    let allowed: &[&str] = match action {
        "key" => &["down", "velocity"],
        "button" => &["down"],
        "encoder" => &["steps"],
        "note" => &["velocity", "channel"],
        _ => &[],
    };
    if let Some(extra) = entry
        .keys()
        .find(|k| !["at", "for", action].contains(&k.as_str()) && !allowed.contains(&k.as_str()))
    {
        bail!("Unknown field \"{extra}\" for {action}");
    }
    let down = match entry.get("down") {
        None => true,
        Some(v) => v.as_bool().context("\"down\" is true or false")?,
    };
    let velocity = number(entry, "velocity")?;
    let id = || integer(entry, action)?.with_context(|| format!("\"{action}\" is a number"));
    let input = match action {
        "key" => {
            let (id, velocity) = (id()?, velocity.unwrap_or(1.) as f32);
            let make = |down| Input::Key { id, down, velocity };
            return Ok(press(at, held, make, down));
        }
        "button" => {
            let id = id()?;
            return Ok(press(at, held, |down| Input::Button { id, down }, down));
        }
        "note" => {
            let note = u8::try_from(id()?).ok().filter(|n| *n < 128);
            let note = note.context("\"note\" is 0 to 127")?;
            let channel = integer(entry, "channel")?.unwrap_or(0);
            ensure!((0..16).contains(&channel), "\"channel\" is 0 to 15");
            let velocity = velocity.unwrap_or(100.) as u8;
            let on = Input::Midi([0x90 | channel as u8, note, velocity.min(127)]);
            let off = Input::Midi([0x80 | channel as u8, note, 0]);
            return Ok(press(at, held, |down| if down { on } else { off }, true));
        }
        "encoder" => Input::Encoder {
            id: id()?,
            steps: number(entry, "steps")?.unwrap_or(1.) as f32,
        },
        "midi" => {
            let bytes = entry["midi"]
                .as_array()
                .filter(|b| (1..=3).contains(&b.len()))
                .context("\"midi\" is one to three bytes")?;
            let bytes: Vec<u8> = bytes
                .iter()
                .map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
                .collect::<Option<_>>()
                .context("MIDI bytes are 0 to 255")?;
            Input::midi(&bytes)
        }
        _ => Input::Master(
            entry[action]
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .filter(|v| *v < 128)
                .context("\"master\" is 0 to 127")?,
        ),
    };
    ensure!(held.is_none(), "\"for\" applies to key, button and note");
    Ok(vec![(at, input)])
}

fn press(
    at: f64,
    held: Option<f64>,
    make: impl Fn(bool) -> Input,
    down: bool,
) -> Vec<(f64, Input)> {
    let mut timed = vec![(at, make(down))];
    if let Some(held) = held {
        timed.push((at + held.max(0.), make(false)));
    }
    timed
}

fn number(entry: &Map<String, Value>, key: &str) -> Result<Option<f64>> {
    entry
        .get(key)
        .map(|v| v.as_f64().with_context(|| format!("\"{key}\" is a number")))
        .transpose()
}

fn integer(entry: &Map<String, Value>, key: &str) -> Result<Option<i32>> {
    entry
        .get(key)
        .map(|v| {
            v.as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .with_context(|| format!("\"{key}\" is an integer"))
        })
        .transpose()
}
