use super::{Shared, engine::Sink};
use anyhow::{Context, Result};
use js_sys::{Array, Float32Array};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, atomic::Ordering::Relaxed},
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AudioContext, AudioContextState, AudioWorkletNode, AudioWorkletNodeOptions, Blob,
    BlobPropertyBag, MessageEvent, Url,
};

const WORKLET: &str = include_str!("worklet.js");

struct Output {
    context: AudioContext,
    node: AudioWorkletNode,
    epoch: Cell<u32>,
    played: Cell<u64>,
    short: Cell<u64>,
    _listen: Closure<dyn Fn(MessageEvent)>,
    _resume: Closure<dyn Fn()>,
}

thread_local! {
    static OUTPUT: RefCell<Option<Rc<Output>>> = const { RefCell::new(None) };
}

async fn output() -> Result<Rc<Output>> {
    if let Some(output) = OUTPUT.with(|o| o.borrow().clone()) {
        return Ok(output);
    }
    let context = AudioContext::new().map_err(crate::web::js_error)?;
    let options = BlobPropertyBag::new();
    options.set_type("text/javascript");
    let parts = Array::of1(&JsValue::from_str(WORKLET));
    let blob =
        Blob::new_with_str_sequence_and_options(&parts, &options).map_err(crate::web::js_error)?;
    let url = Url::create_object_url_with_blob(&blob).map_err(crate::web::js_error)?;
    let added = context
        .audio_worklet()
        .and_then(|worklet| worklet.add_module(&url))
        .map_err(crate::web::js_error)?;
    JsFuture::from(added).await.map_err(crate::web::js_error)?;
    let _ = Url::revoke_object_url(&url);
    let options = AudioWorkletNodeOptions::new();
    options.set_number_of_inputs(0);
    options.set_output_channel_count(&Array::of1(&JsValue::from(2)));
    let node = AudioWorkletNode::new_with_options(&context, "fm1-out", &options)
        .map_err(crate::web::js_error)?;
    node.connect_with_audio_node(&context.destination())
        .map_err(crate::web::js_error)?;
    let output = Rc::new_cyclic(|weak: &std::rc::Weak<Output>| {
        let listen = {
            let weak = weak.clone();
            Closure::<dyn Fn(MessageEvent)>::new(move |event: MessageEvent| {
                let Some(output) = weak.upgrade() else { return };
                let report: Array = event.data().unchecked_into();
                if report.get(0).as_f64() == Some(f64::from(output.epoch.get())) {
                    output
                        .played
                        .set(report.get(1).as_f64().unwrap_or(0.) as u64);
                    output
                        .short
                        .set(report.get(2).as_f64().unwrap_or(0.) as u64);
                }
            })
        };
        let resume = {
            let context = context.clone();
            Closure::<dyn Fn()>::new(move || {
                if context.state() == AudioContextState::Suspended {
                    let _ = context.resume();
                }
            })
        };
        Output {
            context: context.clone(),
            node: node.clone(),
            epoch: Cell::new(0),
            played: Cell::new(0),
            short: Cell::new(0),
            _listen: listen,
            _resume: resume,
        }
    });
    if let Ok(port) = output.node.port() {
        port.set_onmessage(Some(output._listen.as_ref().unchecked_ref()));
    }
    if let Some(document) = web_sys::window().and_then(|w| w.document()) {
        for kind in ["pointerdown", "keydown", "touchend"] {
            let _ = document
                .add_event_listener_with_callback(kind, output._resume.as_ref().unchecked_ref());
        }
    }
    let _ = output.context.resume();
    OUTPUT.with(|o| *o.borrow_mut() = Some(output.clone()));
    Ok(output)
}

pub struct Device {
    output: Rc<Output>,
    pushed: u64,
    short: u64,
    rate: u32,
    shared: Arc<Shared>,
}

impl Device {
    pub async fn open(shared: Arc<Shared>) -> Result<Self> {
        let output = output().await.context("Web Audio is unavailable")?;
        let epoch = output.epoch.get() + 1;
        output.epoch.set(epoch);
        output.played.set(0);
        output.short.set(0);
        output
            .node
            .port()
            .map_err(crate::web::js_error)?
            .post_message(&JsValue::from(epoch))
            .map_err(crate::web::js_error)?;
        let rate = output.context.sample_rate() as u32;
        Ok(Self {
            output,
            pushed: 0,
            short: 0,
            rate,
            shared,
        })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }
}

impl Sink for Device {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn queued(&self) -> Option<usize> {
        Some(self.pushed.saturating_sub(self.output.played.get()) as usize)
    }

    fn ahead(&self) -> usize {
        self.rate as usize / 24
    }

    fn push(&mut self, frames: &[[f32; 2]]) {
        let chunk = Float32Array::new_with_length(frames.len() as u32 * 2);
        chunk.copy_from(frames.as_flattened());
        let buffer = chunk.buffer();
        if let Ok(port) = self.output.node.port() {
            let _ = port.post_message_with_transferable(&chunk, &Array::of1(&buffer));
        }
        self.pushed += frames.len() as u64;
        let short = self.output.short.get();
        if short > self.short {
            self.shared
                .meters
                .underruns
                .fetch_add(short - self.short, Relaxed);
            self.short = short;
        }
        let played = self.output.played.get();
        self.shared.meters.played.store(played, Relaxed);
        self.shared.audio_ready.store(true, Relaxed);
    }

    fn failed(&mut self) -> bool {
        false
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.shared.audio_ready.store(false, Relaxed);
        let epoch = self.output.epoch.get() + 1;
        self.output.epoch.set(epoch);
        if let Ok(port) = self.output.node.port() {
            let _ = port.post_message(&JsValue::from(epoch));
        }
    }
}
