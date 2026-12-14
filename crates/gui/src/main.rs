#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod logging;

use std::process::ExitCode;

fn main() -> ExitCode {
    // SAFETY: this is the first line of `main`, before logging, the runtimes or anything else starts a thread.
    let mailbox = unsafe { lodestone_launcher::choose_present_mode() };
    // The roots come first: the logs go to the config folder of the roots the launcher runs under.
    lodestone_launcher::prepare();
    if let Err(e) = logging::setup_logging() {
        eprintln!(": {e}");
    }
    if mailbox {
        tracing::info!("Presenting with mailbox: NVIDIA under Wayland trails the pointer with vsync's queue (ICED_PRESENT_MODE=vsync restores it)");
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
