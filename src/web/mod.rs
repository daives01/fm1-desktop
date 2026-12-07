pub mod fs;

use anyhow::{Context, Result, anyhow, ensure};
use js_sys::{Array, Promise, Uint8Array};
use std::time::Duration;
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, Response, Url};

#[wasm_bindgen(module = "/src/web/jit.js")]
extern "C" {
    fn bind_jit(memory: JsValue, table: JsValue);
}

pub fn start() {
    bind_jit(wasm_bindgen::memory(), wasm_bindgen::function_table());
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&info.to_string().into());
    }));
    wasm_bindgen_futures::spawn_local(async {
        fs::load().await;
        crate::ui::run();
    });
}

pub fn js_error(value: JsValue) -> anyhow::Error {
    let text = value
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| value.as_string())
        .unwrap_or_else(|| format!("{value:?}"));
    anyhow!(text)
}

pub async fn fetch(url: &str, limit: u64) -> Result<Vec<u8>> {
    let window = web_sys::window().context("No window")?;
    let response: Response = JsFuture::from(window.fetch_with_str(url))
        .await
        .map_err(js_error)
        .with_context(|| format!("Download {url}"))?
        .unchecked_into();
    ensure!(
        response.ok(),
        "Download failed: HTTP {} for {url}",
        response.status()
    );
    let body = JsFuture::from(response.array_buffer().map_err(js_error)?)
        .await
        .map_err(js_error)?;
    let bytes = Uint8Array::new(&body);
    ensure!(
        u64::from(bytes.length()) <= limit,
        "Download exceeded {limit} bytes"
    );
    Ok(bytes.to_vec())
}

pub fn stamp() -> String {
    let now = js_sys::Date::new_0();
    format!(
        "{:04}-{:02}-{:02} {:02}{:02}{:02}",
        now.get_full_year(),
        now.get_month() + 1,
        now.get_date(),
        now.get_hours(),
        now.get_minutes(),
        now.get_seconds()
    )
}

pub async fn sleep(time: Duration) {
    let ms = time.as_secs_f64() * 1000.;
    let promise = Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms.ceil() as i32);
        }
    });
    let _ = JsFuture::from(promise).await;
}

pub fn download(name: &str, bytes: &[u8], kind: &str) -> Result<()> {
    let options = BlobPropertyBag::new();
    options.set_type(kind);
    let parts = Array::of1(&Uint8Array::from(bytes));
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options).map_err(js_error)?;
    let url = Url::create_object_url_with_blob(&blob).map_err(js_error)?;
    let document = web_sys::window()
        .and_then(|w| w.document())
        .context("No document")?;
    let link: HtmlAnchorElement = document
        .create_element("a")
        .map_err(js_error)?
        .unchecked_into();
    link.set_href(&url);
    link.set_download(name);
    let body = document.body().context("No page body")?;
    body.append_child(&link).map_err(js_error)?;
    link.click();
    link.remove();
    wasm_bindgen_futures::spawn_local(async move {
        sleep(Duration::from_secs(60)).await;
        let _ = Url::revoke_object_url(&url);
    });
    Ok(())
}
