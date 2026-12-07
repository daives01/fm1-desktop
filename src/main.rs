mod au_install;
mod bridge;
mod catalog;
mod cli;
mod diag;
mod firmware;
mod hub;
mod link;
mod link_tools;
mod media;
mod midi;
mod paths;
mod run;
mod session;
mod session_log;
mod ui;
mod update;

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
