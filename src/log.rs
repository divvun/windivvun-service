//! A log to find faults with, kept only when it is asked for.

use std::sync::{Mutex, Once};

use tracing::level_filters::LevelFilter;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::prelude::*;

use crate::system;

/// Logging is on while this file or folder exists in `%ProgramFiles%\WinDivvun`.
const SWITCH: &str = "debug";

/// Starts logging to `windivvun.log` in the temporary folder, if it is on.
/// In the spell checking host that is
/// `%LOCALAPPDATA%\Packages\microsoft^windows^spellchecking^host\AC\Temp`.
///
/// Only what this crate logs is kept, and it never logs the text being checked.
/// The libraries under it log every word.
pub fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        if !system::program_files()
            .join("WinDivvun")
            .join(SWITCH)
            .exists()
        {
            return;
        }
        let path = std::env::temp_dir().join("windivvun.log");
        let Ok(file) = std::fs::File::options()
            .create(true)
            .append(true)
            .open(path)
        else {
            return;
        };
        let log = tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(Mutex::new(file))
            .with_filter(Targets::new().with_target(env!("CARGO_CRATE_NAME"), LevelFilter::DEBUG));
        let _ = tracing_subscriber::registry().with(log).try_init();
        tracing::info!(
            "WinDivvun {} in {:?}, process {}",
            env!("CARGO_PKG_VERSION"),
            std::env::current_exe(),
            std::process::id()
        );
    });
}
