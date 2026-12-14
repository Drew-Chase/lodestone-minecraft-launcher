#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod logging;

use std::process::ExitCode;

fn main() -> ExitCode {
    // The roots come first: the logs go to the config folder of the roots the launcher runs under.
    lodestone_launcher::prepare();
    // SAFETY: `prepare` starts no thread, and logging, the runtimes and everything else that does start one come after.
    unsafe { lodestone_launcher::choose_present_mode() };
    if let Err(e) = logging::setup_logging() {
        eprintln!(": {e}");
    }
    if let Err(e) = color_eyre::install() {
        eprintln!("failed to install color-eyre: {e}");
    }
    logging::flush_on_panic();

    let code = match lodestone_launcher::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", e);
            ExitCode::FAILURE
        }
    };
    logging::flush();
    code
}
