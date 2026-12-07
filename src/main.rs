#![cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "the command-line tools, the Audio Unit bridge and sample-rate switching are native-only"
    )
)]

#[cfg(not(target_arch = "wasm32"))]
mod au_install;
#[cfg_attr(target_arch = "wasm32", path = "web/bridge.rs")]
mod bridge;
mod catalog;
#[cfg(not(target_arch = "wasm32"))]
mod cli;
mod diag;
mod firmware;
mod hub;
mod link;
#[cfg(not(target_arch = "wasm32"))]
mod link_tools;
mod media;
mod midi;
mod paths;
#[cfg(not(target_arch = "wasm32"))]
mod run;
mod session;
mod session_log;
mod ui;
#[cfg_attr(target_arch = "wasm32", path = "web/update.rs")]
mod update;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
use std::fs;
#[cfg(target_arch = "wasm32")]
use web::fs;

#[cfg(target_arch = "wasm32")]
fn main() {
    web::start();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    if let Some(result) = cli::dispatch(&std::env::args().skip(1).collect::<Vec<_>>()) {
        if let Err(error) = result {
            #[expect(clippy::print_stderr, reason = "command-line errors")]
            {
                eprintln!("{error:#}");
            }
            std::process::exit(1);
        }
        return;
    }

    ui::run();
}
