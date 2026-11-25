//! `fa-collector.exe`: started by the scheduled task "FrameAutopsy Collector" at logon, elevated.
#![forbid(unsafe_code)]

use fa_collector::config::MUTEX_SDDL;
use fa_collector::run::{data_dir, run, MUTEX_NAME};
use fa_win::harden::{restrict_dll_search, SingleInstance};
use std::process::ExitCode;

fn main() -> ExitCode {
    // A headless task has no console: a panic would vanish. Put it in the log (message and place, no data).
    std::panic::set_hook(Box::new(|info| {
        let mut log = fa_collector::log::Log::new(&data_dir(), 1 << 20);
        log.line(&format!("PANIC: {info}"));
    }));
    if let Err(e) = restrict_dll_search() {
        eprintln!("fa-collector: cannot restrict the DLL search path: {e}");
        return ExitCode::from(4);
    }
    let _instance = match SingleInstance::acquire(MUTEX_NAME, MUTEX_SDDL) {
        Ok(Some(i)) => i,
        Ok(None) => return ExitCode::SUCCESS, // a collector already runs
        Err(e) => {
            eprintln!("fa-collector: single-instance mutex failed: {e}");
            return ExitCode::from(4);
        }
    };
    match run(&data_dir()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fa-collector: {e}");
            ExitCode::FAILURE
        }
    }
}
