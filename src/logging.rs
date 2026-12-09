//! Logging subsystem with dual output.
//!
//! Logs are written to two destinations simultaneously:
//!
//! - **Console** (when a terminal is attached) — ANSI-colored output with
//!   tree-style formatting for multi-line messages (via `owo-colors`).
//! - **File** — rotating log files under `<exe_dir>/logs/`, sized at
//!   10 MB with up to 7 files retained.
//!
//! The log level can be overridden via the `RUST_LOG` environment variable.
//! The `log_level` setting in `pusk.toml` is the default when `RUST_LOG`
//! is not set.

use crate::error::UpdaterError;
use flexi_logger::{
    Cleanup, Criterion, DeferredNow, Duplicate, FileSpec, Logger, Naming, Record,
};
use owo_colors::OwoColorize;
use std::fs;

/// Initialise the logging subsystem.
///
/// Logs are written to both the console (with ANSI colours) and a rotating
/// file under `<exe_dir>/logs/`. Rotation is size-based (10 MB) with 7 files
/// kept.
pub fn init_logging(level: &str) -> Result<(), UpdaterError> {
    let effective_level = std::env::var("RUST_LOG")
        .unwrap_or_else(|_| level.to_string());

    let log_dir = {
        let mut path = std::env::current_exe()?;
        path.pop();
        path.push("logs");
        path
    };
    fs::create_dir_all(&log_dir)?;

    Logger::try_with_str(&effective_level)
        .map_err(|e| UpdaterError::LoggingSetup(e.to_string()))?
        .format_for_stderr(console_format)
        .format_for_files(file_format)
        .duplicate_to_stderr(Duplicate::All)
        .log_to_file(FileSpec::default().directory(log_dir))
        .rotate(
            Criterion::Size(10_000_000),
            Naming::Timestamps,
            Cleanup::KeepLogFiles(7),
        )
        .start()
        .map_err(|e| UpdaterError::LoggingSetup(e.to_string()))?;
    Ok(())
}

fn console_format(
    w: &mut dyn std::io::Write,
    now: &mut DeferredNow,
    record: &Record,
) -> std::io::Result<()> {
    let time = now.now().format("%H:%M:%S").to_string();
    let level_str = match record.level() {
        log::Level::Error => "ERROR".red().bold().to_string(),
        log::Level::Warn => "WARN".yellow().bold().to_string(),
        log::Level::Info => "INFO".green().bold().to_string(),
        log::Level::Debug => "DEBUG".blue().bold().to_string(),
        log::Level::Trace => "TRACE".cyan().bold().to_string(),
    };

    let raw_msg = format!("{}", record.args());
    let message = format_tree_lines(&raw_msg);
    writeln!(w, "[{time}] {level_str}\n{message}")
}

fn file_format(
    w: &mut dyn std::io::Write,
    now: &mut DeferredNow,
    record: &Record,
) -> std::io::Result<()> {
    let message = format!("{}", record.args()).replace('\n', "\n  ");
    writeln!(
        w,
        "{} [{}]\n  {}",
        now.now().format("%Y-%m-%d %H:%M:%S"),
        record.level(),
        message
    )
}

fn format_tree_lines(msg: &str) -> String {
    let lines: Vec<&str> = msg
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect();

    let mut result = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i == 0 {
            result.push_str(line);
        } else if i == lines.len() - 1 {
            result.push_str(&format!("\n└─ {}", line));
        } else {
            result.push_str(&format!("\n├─ {}", line));
        }
    }
    result
}
