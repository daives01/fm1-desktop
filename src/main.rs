mod catalog;
mod firmware;
mod media;

mod midi;
mod mirror;
mod replay;

mod session;
mod ui;

fn main() {
    if let Some(result) = replay::dispatch(&std::env::args().skip(1).collect::<Vec<_>>()) {
        if let Err(error) = result {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        return;
    }

    ui::run();
}
