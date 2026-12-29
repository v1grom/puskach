//! CLI definition for the `pusk` binary.
//!
//! Commands are built programmatically via [`clap`] builder API with
//! localised help text from [`crate::localization`].
//!
//! | CLI command | Handler |
//! |-------------|---------|
//! | `pusk init <app>` | [`crate::init::init_app`] |
//! | `pusk deploy <app>` | [`crate::init::deploy_version`] |
//! | `pusk launch <app>` | [`crate::launcher::launch_app`] |
//! | `pusk prefetch <app>` | [`crate::delivery::prefetch_version`] |
//! | `pusk install-path` | [`crate::setup::install_path`] |
//! | `pusk daemon [action]` | [`crate::service`] or [`crate::delivery::DeliveryService`] |
//! | `pusk schedule install\|remove\|status` | [`crate::scheduler`] |
//! | `pusk cache clear [app]` | [`crate::cache::CacheManager`] |
//! | `pusk info [app]` | inline in `main.rs` |
//! | `pusk remove <app>` | [`crate::init::remove_app`] / [`crate::init::remove_all`] |

use crate::localization;
use clap::{Arg, Command};
use std::path::PathBuf;

/// Parsed CLI arguments.
#[derive(Debug)]
pub struct Cli {
    /// Hidden flag: run as Windows service (used by SCM)
    pub service: bool,
    /// Parsed subcommand
    pub command: Commands,
}

/// Available sub-commands.
#[derive(Debug)]
pub enum Commands {
    Init {
        app: String,
        file: Option<PathBuf>,
        dir: Option<PathBuf>,
        smb_root: Option<String>,
        output: Option<PathBuf>,
        version: Option<String>,
        force: bool,
        copy: bool,
        /// Launch args to persist in `[apps.X].args` (None = leave untouched)
        args: Option<Vec<String>>,
    },
    Launch {
        app: String,
        version: Option<String>,
        /// Extra args appended after the configured `args` for this run only
        args: Vec<String>,
        /// Wait for the application window (`None` = use `wait_for_start`)
        wait: Option<bool>,
    },
    Daemon {
        action: Option<DaemonAction>,
        oneshot: bool,
    },
    Prefetch {
        app: String,
        version: Option<String>,
    },
    Info {
        app: Option<String>,
    },
    Deploy {
        app: String,
        file: Option<PathBuf>,
        dir: Option<PathBuf>,
        version: Option<String>,
        copy: bool,
        force: bool,
        /// Launch args to persist in `[apps.X].args` (None = leave untouched)
        args: Option<Vec<String>>,
    },
    InstallPath,
    Remove {
        app: Option<String>,
        all: bool,
    },
    Schedule {
        action: ScheduleAction,
        interval: Option<u64>,
    },
    Cache {
        action: CacheAction,
    },
}

/// Daemon service management subcommands.
#[derive(Debug, PartialEq)]
pub enum DaemonAction {
    Register,
    Unregister,
    Start,
    Stop,
    Status,
}

/// Scheduled task management subcommands.
#[derive(Debug, PartialEq)]
pub enum ScheduleAction {
    Install,
    Remove,
    Status,
}

/// Cache management subcommands.
#[derive(Debug, PartialEq)]
pub enum CacheAction {
    Clear { app: Option<String> },
}

/// Build the full clap `Command` tree with localised help text.
pub fn build_cli() -> Command {
    let app_arg = |help: &'static str| {
        Arg::new("app")
            .required(true)
            .help(help)
    };

    let version_arg = || {
        Arg::new("version")
            .long("version")
            .help(localization::cmd_version_help_long())
    };

    let file_arg = |help: &'static str| {
        Arg::new("file")
            .long("file")
            .conflicts_with("dir")
            .help(help)
    };

    let copy_arg = || {
        Arg::new("copy")
            .long("copy")
            .short('c')
            .action(clap::ArgAction::SetTrue)
            .help(localization::cmd_copy_help())
    };

    // Trailing args, captured only after a literal `--` (e.g. `pusk launch app -- --foo bar`)
    let args_arg = |help: &'static str| {
        Arg::new("args")
            .num_args(0..)
            .allow_hyphen_values(true)
            .last(true)
            .value_name("ARGS")
            .help(help)
    };

    let init_cmd = Command::new("init")
        .about(localization::cmd_init_about())
        .arg(app_arg(localization::cmd_init_app_help()))
        .arg(file_arg(localization::cmd_init_file_help()))
        .arg(
            Arg::new("dir")
                .long("dir")
                .help(localization::cmd_init_dir_help()),
        )
        .arg(
            Arg::new("smb_root")
                .long("smb-root")
                .help(localization::cmd_init_smb_root_help()),
        )
        .arg(
            Arg::new("output")
                .short('o')
                .long("output")
                .help(localization::cmd_init_output_help()),
        )
        .arg(version_arg().help(localization::cmd_init_version_help()))
        .arg(
            Arg::new("force")
                .long("force")
                .short('f')
                .action(clap::ArgAction::SetTrue)
                .help(localization::cmd_init_force_help()),
        )
        .arg(copy_arg())
        .arg(args_arg(localization::cmd_args_help()));

    let launch_cmd = Command::new("launch")
        .about(localization::cmd_launch_about())
        .arg(app_arg(localization::cmd_launch_app_help()))
        .arg(version_arg())
        .arg(
            Arg::new("wait")
                .long("wait")
                .action(clap::ArgAction::SetTrue)
                .conflicts_with("no_wait")
                .help(localization::cmd_launch_wait_help()),
        )
        .arg(
            Arg::new("no_wait")
                .long("no-wait")
                .action(clap::ArgAction::SetTrue)
                .help(localization::cmd_launch_no_wait_help()),
        )
        .arg(args_arg(localization::cmd_launch_args_help()));

    let daemon_cmd = Command::new("daemon")
        .about(localization::cmd_daemon_about())
        .arg(
            Arg::new("oneshot")
                .long("oneshot")
                .action(clap::ArgAction::SetTrue)
                .help(localization::cmd_daemon_oneshot_help()),
        )
        .subcommand(Command::new("register").about(localization::cmd_daemon_register_about()))
        .subcommand(Command::new("unregister").about(localization::cmd_daemon_unregister_about()))
        .subcommand(Command::new("start").about(localization::cmd_daemon_start_about()))
        .subcommand(Command::new("stop").about(localization::cmd_daemon_stop_about()))
        .subcommand(Command::new("status").about(localization::cmd_daemon_status_about()));

    let prefetch_cmd = Command::new("prefetch")
        .about(localization::cmd_prefetch_about())
        .arg(app_arg(localization::cmd_launch_app_help()))
        .arg(version_arg());

    let info_cmd = Command::new("info")
        .about(localization::cmd_info_about())
        .arg(
            Arg::new("app")
                .help(localization::cmd_info_app_help()),
        );

    let deploy_cmd = Command::new("deploy")
        .about(localization::cmd_deploy_about())
        .arg(app_arg(localization::cmd_deploy_app_help()))
        .arg(file_arg(localization::cmd_deploy_file_help()))
        .arg(
            Arg::new("dir")
                .long("dir")
                .help(localization::cmd_deploy_dir_help()),
        )
        .arg(version_arg())
        .arg(copy_arg())
        .arg(
            Arg::new("force")
                .long("force")
                .short('f')
                .action(clap::ArgAction::SetTrue)
                .help(localization::cmd_init_force_help()),
        )
        .arg(args_arg(localization::cmd_args_help()));

    let install_path_cmd = Command::new("install-path")
        .about(localization::cmd_install_path_about());

    let remove_cmd = Command::new("remove")
        .about(localization::cmd_remove_about())
        .arg(
            Arg::new("app")
                .help(localization::cmd_remove_app_help()),
        )
        .arg(
            Arg::new("all")
                .long("all")
                .action(clap::ArgAction::SetTrue)
                .help(localization::cmd_remove_all_help()),
        );

    let schedule_cmd = Command::new("schedule")
        .about(localization::cmd_schedule_about())
        .subcommand(
            Command::new("install")
                .about(localization::cmd_schedule_install_about())
                .arg(
                    Arg::new("interval")
                        .long("interval")
                        .value_parser(clap::value_parser!(u64))
                        .help(localization::cmd_schedule_interval_help()),
                ),
        )
        .subcommand(
            Command::new("remove")
                .about(localization::cmd_schedule_remove_about()),
        )
        .subcommand(
            Command::new("status")
                .about(localization::cmd_schedule_status_about()),
        );

    let cache_cmd = Command::new("cache")
        .about(localization::cmd_cache_about())
        .subcommand(
            Command::new("clear")
                .about(localization::cmd_cache_clear_about())
                .arg(
                    Arg::new("app")
                        .help(localization::cmd_cache_clear_app_help()),
                ),
        );

    Command::new("pusk")
        .about(localization::cli_about())
        .arg(
            Arg::new("service")
                .long("service")
                .action(clap::ArgAction::SetTrue)
                .hide(true),
        )
        .subcommand(init_cmd)
        .subcommand(launch_cmd)
        .subcommand(daemon_cmd)
        .subcommand(prefetch_cmd)
        .subcommand(info_cmd)
        .subcommand(deploy_cmd)
        .subcommand(install_path_cmd)
        .subcommand(remove_cmd)
        .subcommand(schedule_cmd)
        .subcommand(cache_cmd)
}

/// Parse raw CLI args into [`Cli`].
pub fn parse() -> Cli {
    let matches = build_cli().get_matches();
    let service = matches.get_flag("service");

    let command = match matches.subcommand() {
        Some(("init", sub)) => Commands::Init {
            app: sub.get_one::<String>("app").unwrap().clone(),
            file: sub.get_one::<String>("file").map(PathBuf::from),
            dir: sub.get_one::<String>("dir").map(PathBuf::from),
            smb_root: sub.get_one::<String>("smb_root").cloned(),
            output: sub.get_one::<String>("output").map(PathBuf::from),
            version: sub.get_one::<String>("version").cloned(),
            force: sub.get_flag("force"),
            copy: sub.get_flag("copy"),
            args: sub.get_many::<String>("args").map(|v| v.cloned().collect()),
        },
        Some(("launch", sub)) => Commands::Launch {
            app: sub.get_one::<String>("app").unwrap().clone(),
            version: sub.get_one::<String>("version").cloned(),
            args: sub
                .get_many::<String>("args")
                .map(|v| v.cloned().collect())
                .unwrap_or_default(),
            wait: if sub.get_flag("wait") {
                Some(true)
            } else if sub.get_flag("no_wait") {
                Some(false)
            } else {
                None
            },
        },
        Some(("daemon", sub)) => {
            let oneshot = sub.get_flag("oneshot");
            let action = sub.subcommand().map(|(name, _)| match name {
                "register" => DaemonAction::Register,
                "unregister" => DaemonAction::Unregister,
                "start" => DaemonAction::Start,
                "stop" => DaemonAction::Stop,
                "status" => DaemonAction::Status,
                _ => unreachable!(),
            });
            Commands::Daemon { action, oneshot }
        }
        Some(("prefetch", sub)) => Commands::Prefetch {
            app: sub.get_one::<String>("app").unwrap().clone(),
            version: sub.get_one::<String>("version").cloned(),
        },
        Some(("info", sub)) => Commands::Info {
            app: sub.get_one::<String>("app").cloned(),
        },
        Some(("deploy", sub)) => Commands::Deploy {
            app: sub.get_one::<String>("app").unwrap().clone(),
            file: sub.get_one::<String>("file").map(PathBuf::from),
            dir: sub.get_one::<String>("dir").map(PathBuf::from),
            version: sub.get_one::<String>("version").cloned(),
            copy: sub.get_flag("copy"),
            force: sub.get_flag("force"),
            args: sub.get_many::<String>("args").map(|v| v.cloned().collect()),
        },
        Some(("install-path", _)) => Commands::InstallPath,
        Some(("remove", sub)) => Commands::Remove {
            app: sub.get_one::<String>("app").cloned(),
            all: sub.get_flag("all"),
        },
        Some(("schedule", sub)) => {
            let (action, interval) = match sub.subcommand() {
                Some(("install", s)) => (
                    ScheduleAction::Install,
                    s.get_one::<u64>("interval").copied(),
                ),
                Some(("remove", _)) => (ScheduleAction::Remove, None),
                Some(("status", _)) => (ScheduleAction::Status, None),
                _ => {
                    build_cli().print_help().ok();
                    std::process::exit(0);
                }
            };
            Commands::Schedule { action, interval }
        }
        Some(("cache", sub)) => {
            let action = match sub.subcommand() {
                Some(("clear", s)) => CacheAction::Clear {
                    app: s.get_one::<String>("app").cloned(),
                },
                _ => {
                    build_cli().print_help().ok();
                    std::process::exit(0);
                }
            };
            Commands::Cache { action }
        }
        _ => {
            build_cli().print_help().ok();
            std::process::exit(0);
        }
    };

    Cli { service, command }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parse_init() {
        let cli = parse_from(["pusk", "init", "myapp"]);
        match cli.command {
            Commands::Init { app, force, copy, .. } => {
                assert_eq!(app, "myapp");
                assert!(!force);
                assert!(!copy);
            }
            _ => panic!("expected Init command"),
        }
    }

    #[test]
    fn cli_parse_launch_with_version() {
        let cli = parse_from(["pusk", "launch", "myapp", "--version", "1.0.0"]);
        match cli.command {
            Commands::Launch { app, version, args, .. } => {
                assert_eq!(app, "myapp");
                assert_eq!(version.as_deref(), Some("1.0.0"));
                assert!(args.is_empty());
            }
            _ => panic!("expected Launch command"),
        }
    }

    #[test]
    fn cli_parse_launch_with_extra_args() {
        let cli = parse_from([
            "pusk", "launch", "myapp", "--", "--minimized", "--port", "8080",
        ]);
        match cli.command {
            Commands::Launch { app, args, .. } => {
                assert_eq!(app, "myapp");
                assert_eq!(args, vec!["--minimized", "--port", "8080"]);
            }
            _ => panic!("expected Launch command"),
        }
    }

    #[test]
    fn cli_parse_launch_wait_flags() {
        let cli = parse_from(["pusk", "launch", "myapp", "--wait"]);
        match cli.command {
            Commands::Launch { wait, .. } => assert_eq!(wait, Some(true)),
            _ => panic!("expected Launch command"),
        }

        let cli = parse_from(["pusk", "launch", "myapp", "--no-wait"]);
        match cli.command {
            Commands::Launch { wait, .. } => assert_eq!(wait, Some(false)),
            _ => panic!("expected Launch command"),
        }

        let cli = parse_from(["pusk", "launch", "myapp"]);
        match cli.command {
            Commands::Launch { wait, .. } => assert_eq!(wait, None),
            _ => panic!("expected Launch command"),
        }
    }

    #[test]
    fn cli_parse_init_with_args() {
        let cli = parse_from(["pusk", "init", "myapp", "--", "--fullscreen"]);
        match cli.command {
            Commands::Init { app, args, .. } => {
                assert_eq!(app, "myapp");
                assert_eq!(args, Some(vec!["--fullscreen".to_string()]));
            }
            _ => panic!("expected Init command"),
        }
    }

    #[test]
    fn cli_parse_init_without_args_is_none() {
        let cli = parse_from(["pusk", "init", "myapp"]);
        match cli.command {
            Commands::Init { args, .. } => assert!(args.is_none()),
            _ => panic!("expected Init command"),
        }
    }

    #[test]
    fn cli_parse_deploy_with_args() {
        let cli = parse_from(["pusk", "deploy", "myapp", "--", "--silent"]);
        match cli.command {
            Commands::Deploy { app, args, .. } => {
                assert_eq!(app, "myapp");
                assert_eq!(args, Some(vec!["--silent".to_string()]));
            }
            _ => panic!("expected Deploy command"),
        }
    }

    #[test]
    fn cli_parse_init_with_flags() {
        let cli = parse_from([
            "pusk",
            "init",
            "myapp",
            "--force",
            "--copy",
            "--version",
            "2.0.0",
        ]);
        match cli.command {
            Commands::Init {
                app,
                force,
                copy,
                version,
                ..
            } => {
                assert_eq!(app, "myapp");
                assert!(force);
                assert!(copy);
                assert_eq!(version.as_deref(), Some("2.0.0"));
            }
            _ => panic!("expected Init command"),
        }
    }

    #[test]
    fn cli_parse_init_with_dir() {
        let cli = parse_from([
            "pusk",
            "init",
            "myapp",
            "--dir",
            "/some/path",
        ]);
        match cli.command {
            Commands::Init { app, dir, file, .. } => {
                assert_eq!(app, "myapp");
                assert_eq!(dir, Some(PathBuf::from("/some/path")));
                assert!(file.is_none());
            }
            _ => panic!("expected Init command"),
        }
    }

    #[test]
    fn cli_parse_daemon_foreground() {
        let cli = parse_from(["pusk", "daemon"]);
        match cli.command {
            Commands::Daemon { action, oneshot } => {
                assert!(action.is_none());
                assert!(!oneshot);
            }
            _ => panic!("expected Daemon command"),
        }
    }

    #[test]
    fn cli_parse_daemon_oneshot() {
        let cli = parse_from(["pusk", "daemon", "--oneshot"]);
        match cli.command {
            Commands::Daemon { action, oneshot } => {
                assert!(action.is_none());
                assert!(oneshot);
            }
            _ => panic!("expected Daemon command"),
        }
    }

    #[test]
    fn cli_parse_daemon_actions() {
        for (args, expected) in [
            (&["daemon", "register"][..], DaemonAction::Register),
            (&["daemon", "unregister"][..], DaemonAction::Unregister),
            (&["daemon", "start"][..], DaemonAction::Start),
            (&["daemon", "stop"][..], DaemonAction::Stop),
            (&["daemon", "status"][..], DaemonAction::Status),
        ] {
            let cli = parse_from(
                ["pusk"].into_iter().chain(args.iter().copied()),
            );
            match cli.command {
                Commands::Daemon { action, .. } => {
                    assert_eq!(action, Some(expected));
                }
                _ => panic!("expected Daemon command"),
            }
        }
    }

    #[test]
    fn cli_parse_schedule_install() {
        let cli = parse_from(["pusk", "schedule", "install"]);
        match cli.command {
            Commands::Schedule { action, interval } => {
                assert!(matches!(action, ScheduleAction::Install));
                assert!(interval.is_none());
            }
            _ => panic!("expected Schedule command"),
        }
    }

    #[test]
    fn cli_parse_schedule_install_with_interval() {
        let cli = parse_from(["pusk", "schedule", "install", "--interval", "15"]);
        match cli.command {
            Commands::Schedule { action, interval } => {
                assert!(matches!(action, ScheduleAction::Install));
                assert_eq!(interval, Some(15));
            }
            _ => panic!("expected Schedule command"),
        }
    }

    #[test]
    fn cli_parse_schedule_actions() {
        for (args, expected) in [
            (&["schedule", "remove"][..], ScheduleAction::Remove),
            (&["schedule", "status"][..], ScheduleAction::Status),
        ] {
            let cli = parse_from(
                ["pusk"].into_iter().chain(args.iter().copied()),
            );
            match cli.command {
                Commands::Schedule { action, .. } => {
                    assert_eq!(action, expected);
                }
                _ => panic!("expected Schedule command"),
            }
        }
    }

    #[test]
    fn cli_parse_info_all() {
        let cli = parse_from(["pusk", "info"]);
        match cli.command {
            Commands::Info { app } => assert!(app.is_none()),
            _ => panic!("expected Info command"),
        }
    }

    #[test]
    fn cli_parse_deploy() {
        let cli = parse_from(["pusk", "deploy", "myapp"]);
        match cli.command {
            Commands::Deploy { app, copy, force, version, .. } => {
                assert_eq!(app, "myapp");
                assert!(!copy);
                assert!(!force);
                assert!(version.is_none());
            }
            _ => panic!("expected Deploy command"),
        }
    }

    #[test]
    fn cli_parse_deploy_with_flags() {
        let cli = parse_from([
            "pusk",
            "deploy",
            "myapp",
            "--version",
            "2.0.0",
            "--copy",
        ]);
        match cli.command {
            Commands::Deploy { app, copy, force, version, .. } => {
                assert_eq!(app, "myapp");
                assert!(copy);
                assert!(!force);
                assert_eq!(version.as_deref(), Some("2.0.0"));
            }
            _ => panic!("expected Deploy command"),
        }
    }

    #[test]
    fn cli_parse_deploy_with_dir() {
        let cli = parse_from([
            "pusk",
            "deploy",
            "myapp",
            "--dir",
            "/builds/release",
        ]);
        match cli.command {
            Commands::Deploy { app, dir, file, force, .. } => {
                assert_eq!(app, "myapp");
                assert_eq!(dir, Some(PathBuf::from("/builds/release")));
                assert!(file.is_none());
                assert!(!force);
            }
            _ => panic!("expected Deploy command"),
        }
    }

    #[test]
    fn cli_rejects_dir_with_file() {
        for command in ["init", "deploy"] {
            let result = build_cli().try_get_matches_from([
                "pusk",
                command,
                "myapp",
                "--dir",
                r"C:\builds\myapp",
                "--file",
                r"C:\builds\myapp\myapp.exe",
            ]);
            assert!(result.is_err(), "{command} accepted --dir with --file");
        }
    }

    #[test]
    fn cli_parse_deploy_with_force() {
        let cli = parse_from(["pusk", "deploy", "myapp", "--force"]);
        match cli.command {
            Commands::Deploy { app, force, .. } => {
                assert_eq!(app, "myapp");
                assert!(force);
            }
            _ => panic!("expected Deploy command"),
        }
    }

    #[test]
    fn cli_parse_remove_all() {
        let cli = parse_from(["pusk", "remove", "--all"]);
        match cli.command {
            Commands::Remove { all, .. } => assert!(all),
            _ => panic!("expected Remove command"),
        }
    }

    #[test]
    fn cli_parse_install_path() {
        let cli = parse_from(["pusk", "install-path"]);
        assert!(matches!(cli.command, Commands::InstallPath));
    }

    #[test]
    fn cli_parse_cache_clear() {
        // No app
        let cli = parse_from(["pusk", "cache", "clear"]);
        match cli.command {
            Commands::Cache { action } => match action {
                CacheAction::Clear { app } => assert!(app.is_none()),
            },
            _ => panic!("expected Cache command"),
        }
        // With app
        let cli = parse_from(["pusk", "cache", "clear", "myapp"]);
        match cli.command {
            Commands::Cache { action } => match action {
                CacheAction::Clear { app } => {
                    assert_eq!(app.as_deref(), Some("myapp"));
                }
            },
            _ => panic!("expected Cache command"),
        }
    }

    /// Helper to parse from args without calling get_matches
    fn parse_from(args: impl IntoIterator<Item = &'static str>) -> Cli {
        let matches = build_cli()
            .try_get_matches_from(args)
            .expect("parse failed");
        let service = matches.get_flag("service");
        let command = match matches.subcommand() {
            Some(("init", sub)) => Commands::Init {
                app: sub.get_one::<String>("app").unwrap().clone(),
                file: sub.get_one::<String>("file").map(PathBuf::from),
                dir: sub.get_one::<String>("dir").map(PathBuf::from),
                smb_root: sub.get_one::<String>("smb_root").cloned(),
                output: sub.get_one::<String>("output").map(PathBuf::from),
                version: sub.get_one::<String>("version").cloned(),
                force: sub.get_flag("force"),
                copy: sub.get_flag("copy"),
                args: sub.get_many::<String>("args").map(|v| v.cloned().collect()),
            },
            Some(("launch", sub)) => Commands::Launch {
                app: sub.get_one::<String>("app").unwrap().clone(),
                version: sub.get_one::<String>("version").cloned(),
                args: sub
                    .get_many::<String>("args")
                    .map(|v| v.cloned().collect())
                    .unwrap_or_default(),
                wait: if sub.get_flag("wait") {
                    Some(true)
                } else if sub.get_flag("no_wait") {
                    Some(false)
                } else {
                    None
                },
            },
            Some(("daemon", sub)) => {
                let oneshot = sub.get_flag("oneshot");
                let action = sub.subcommand().map(|(name, _)| match name {
                    "register" => DaemonAction::Register,
                    "unregister" => DaemonAction::Unregister,
                    "start" => DaemonAction::Start,
                    "stop" => DaemonAction::Stop,
                    "status" => DaemonAction::Status,
                    _ => unreachable!(),
                });
                Commands::Daemon { action, oneshot }
            }
            Some(("prefetch", sub)) => Commands::Prefetch {
                app: sub.get_one::<String>("app").unwrap().clone(),
                version: sub.get_one::<String>("version").cloned(),
            },
        Some(("info", sub)) => Commands::Info {
            app: sub.get_one::<String>("app").cloned(),
        },
        Some(("deploy", sub)) => Commands::Deploy {
            app: sub.get_one::<String>("app").unwrap().clone(),
            file: sub.get_one::<String>("file").map(PathBuf::from),
            dir: sub.get_one::<String>("dir").map(PathBuf::from),
            version: sub.get_one::<String>("version").cloned(),
            copy: sub.get_flag("copy"),
            force: sub.get_flag("force"),
            args: sub.get_many::<String>("args").map(|v| v.cloned().collect()),
        },
        Some(("install-path", _)) => Commands::InstallPath,
        Some(("remove", sub)) => Commands::Remove {
            app: sub.get_one::<String>("app").cloned(),
            all: sub.get_flag("all"),
        },
        Some(("schedule", sub)) => {
                let action = match sub.subcommand() {
                    Some(("install", s)) => {
                        let interval = s.get_one::<u64>("interval").copied();
                        return Cli {
                            service: false,
                            command: Commands::Schedule { action: ScheduleAction::Install, interval },
                        };
                    }
                    Some(("remove", _)) => ScheduleAction::Remove,
                    Some(("status", _)) => ScheduleAction::Status,
                    _ => panic!("no schedule subcommand"),
                };
                Commands::Schedule { action, interval: None }
            }
            Some(("cache", sub)) => {
                let action = match sub.subcommand() {
                    Some(("clear", s)) => CacheAction::Clear {
                        app: s.get_one::<String>("app").cloned(),
                    },
                    _ => panic!("no cache subcommand"),
                };
                Commands::Cache { action }
            }
            _ => panic!("no subcommand"),
        };
        Cli { service, command }
    }
}
