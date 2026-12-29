use owo_colors::OwoColorize;
use puskach::cli::{self, Commands, CacheAction, DaemonAction, ScheduleAction};
use puskach::config::{AppConfig, Config};
use puskach::delivery;
use puskach::error::{Result, UpdaterError};
use puskach::init;
use puskach::launcher;
use puskach::localization;
use puskach::logging;
use puskach::scheduler;
use puskach::service;
use puskach::setup;
use log::debug;
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Print an error to stderr with colours and tree-formatted detail lines.
fn print_error(err: &UpdaterError) {
    let msg = err.to_string();
    let mut lines = msg.lines();

    // Title line
    if let Some(first) = lines.next() {
        eprintln!("  {} {}", "error:".red().bold(), first);
    }

    // Detail lines (if any) — tree prefix like logging.rs
    let remaining: Vec<&str> = lines.collect();
    for line in remaining.iter() {
        eprintln!("    {line}");
    }
}

/// Main entry point. Calls [`run`] and prints any error before exiting
/// with code 1.
fn main() {
    if !cfg!(windows) {
        eprintln!("puskach supports Windows only");
        process::exit(1);
    }
    // Attach to the parent console (if any) and set DPI awareness before the
    // first output or window. Without a console (shortcut launches) errors are
    // shown with a message box instead of stderr.
    puskach::ui::init();
    puskach::localization::init();
    if let Err(err) = run() {
        log::error!("{err}");
        if puskach::ui::is_silent() {
            puskach::ui::show_error(&err.to_string());
        } else {
            print_error(&err);
        }
        process::exit(1);
    }
}

/// Parses CLI, loads config, and dispatches to the matching sub-command.
fn run() -> Result<()> {
    let cli = cli::parse();

    // Hidden --service flag: when Windows SCM starts us, run as service
    if cli.service {
        service::service_main();
        return Ok(());
    }

    match cli.command {
        Commands::Init {
            app,
            file,
            dir,
            smb_root,
            output,
            version,
            force,
            copy,
            args,
        } => {
            logging::init_logging("info")?;
            init::init_app(init::InitOptions {
                app,
                file,
                dir,
                smb_root,
                output,
                version,
                force,
                copy,
                args,
            })?;
        }
        Commands::Info { app } => {
            let config_path = puskach::locate_config()?;
            let config = Config::load(&config_path)?;
            let apps: Vec<(&String, &AppConfig)> = match &app {
                Some(name) => {
                    let app_config = config.get_app(name)?;
                    vec![(name, app_config)]
                }
                None => config.apps.iter().collect(),
            };
            for (name, app_config) in &apps {
                let current = &app_config.current_version;
                let available = match config.list_smb_versions(name) {
                    Ok(versions) if versions.is_empty() => "[]".to_string(),
                    Ok(versions) => format!("[{}]", versions.join(", ")),
                    Err(e) => format!("N/A ({})", localization::warn_smb_unavailable(&e.to_string())),
                };
                let source = app_config.source_dir.as_deref().unwrap_or("default");
                println!(
                    "{}: current={}, available={}, source={}",
                    name, current, available, source
                );
            }
        }
        Commands::Launch { app, version, args, wait } => {
            let config_path = puskach::locate_config()?;
            let config = Config::load(&config_path)?;
            logging::init_logging(&config.general.log_level)?;
            debug!("Launch mode: app={}, version={:?}", app, version);
            let ver = match version {
                Some(v) => v,
                None => config.get_current(&app)?.to_string(),
            };
            launcher::launch_app(&app, &ver, &config, &args, wait)?;
        }
        Commands::Daemon { action, oneshot } => match action {
            Some(DaemonAction::Register) => service::register()?,
            Some(DaemonAction::Unregister) => service::unregister()?,
            Some(DaemonAction::Start) => service::start()?,
            Some(DaemonAction::Stop) => service::stop()?,
            Some(DaemonAction::Status) => {
                let status = service::status()?;
                println!("Puskach Daemon: {status:?}");
            }
            None if oneshot => {
                // Single check cycle (invoked by Scheduled Task)
                let config_path = puskach::locate_config()?;
                let config = Config::load(&config_path)?;
                logging::init_logging(&config.general.log_level)?;
                log::info!("Daemon oneshot — one check cycle");
                let svc = delivery::DeliveryService::new(&config)?;
                svc.run_once()?;
            }
            None => {
                // Foreground daemon
                let config_path = puskach::locate_config()?;
                let config = Config::load(&config_path)?;
                logging::init_logging(&config.general.log_level)?;

                let running = Arc::new(AtomicBool::new(true));
                let r = running.clone();
                ctrlc::set_handler(move || {
                    log::info!("Завершение daemon...");
                    r.store(false, Ordering::SeqCst);
                })
                .map_err(|e| UpdaterError::Config(format!("Failed to set Ctrl+C handler: {e}")))?;

                log::info!("Daemon mode started");
                delivery::DeliveryService::new(&config)?.run(&running)?;
            }
        },
        Commands::Prefetch { app, version } => {
            let config_path = puskach::locate_config()?;
            let config = Config::load(&config_path)?;
            logging::init_logging(&config.general.log_level)?;
            debug!("Prefetch mode: app={}, version={:?}", app, version);
            let ver = match version {
                Some(v) => v,
                None => config.get_current(&app)?.to_string(),
            };
            delivery::prefetch_version(&app, &ver, &config)?;
        }
        Commands::Deploy { app, file, dir, version, copy, force, args } => {
            logging::init_logging("info")?;
            init::deploy_version(init::DeployOptions {
                app,
                file,
                dir,
                version,
                copy,
                force,
                args,
            })?;
        }
        Commands::InstallPath => {
            logging::init_logging("info")?;
            setup::install_path()?;
        }
        Commands::Remove { app, all } => {
            logging::init_logging("info")?;
            let config_path = puskach::locate_config()?;
            let config = Config::load(&config_path)?;

            if all {
                init::remove_all(&config, &config_path)?;
            } else if let Some(app) = app {
                init::remove_app(&config, &app, &config_path)?;
            } else {
                return Err(UpdaterError::Config(
                    "Specify an application name or use --all".into(),
                ));
            }

            println!("Done.");
        }
        Commands::Schedule { action, interval } => {
            logging::init_logging("info")?;
            match action {
                ScheduleAction::Install => {
                    let interval_min = match interval {
                        Some(i) => i,
                        None => {
                            // Try to read from config, default to 5
                            match puskach::locate_config() {
                                Ok(config_path) => {
                                    match Config::load(&config_path) {
                                        Ok(config) => {
                                            let secs = config.general.check_interval_seconds;
                                            (secs.max(60) / 60).max(1)
                                        }
                                        Err(_) => 5,
                                    }
                                }
                                Err(_) => 5,
                            }
                        }
                    };
                    let pusk_exe = std::env::current_exe()
                        .map_err(|_| UpdaterError::ExecutableNotFound)?;
                    scheduler::install(interval_min, &pusk_exe)?;
                }
                ScheduleAction::Remove => {
                    scheduler::remove()?;
                }
                ScheduleAction::Status => {
                    scheduler::status()?;
                }
            }
        }
        Commands::Cache { action } => match action {
            CacheAction::Clear { app } => {
                match app {
                    Some(a) => {
                        puskach::cache::CacheManager::clear_app(&a)?;
                        println!("{}", localization::msg_cache_cleared_app(&a));
                    }
                    None => {
                        puskach::cache::CacheManager::clear_all()?;
                        println!("{}", localization::msg_cache_cleared());
                    }
                }
            }
        },
    }

    Ok(())
}
