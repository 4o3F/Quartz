//! Quartz process entry point.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, test))]
mod app_icons;
mod bench_query;
#[cfg(windows)]
mod commands;
#[cfg(any(windows, test))]
mod core;
mod data_directory;
mod dump;
mod generate_data;
#[cfg(any(windows, test))]
mod ipc;
mod logging;
#[cfg(any(windows, test))]
mod persistence;
mod platform;
mod query;
mod rules;
mod rules_check;
#[cfg(any(windows, test))]
mod selfreg_external;
mod simulation;
#[cfg_attr(
    not(windows),
    expect(
        dead_code,
        reason = "core storage and recovery run on Windows; offline rule reads are cross-platform"
    )
)]
mod store;

#[cfg(any(windows, test))]
mod instance_name;
#[cfg(any(windows, test))]
mod process_id;
#[cfg(any(windows, test))]
mod tray_mark;
#[cfg(any(windows, test))]
mod tray_summary;
#[cfg(any(windows, test))]
mod tray_tooltip;
#[cfg(any(windows, test))]
mod ui_state;

use std::{path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand, ValueEnum};
#[cfg(windows)]
use snafu::ResultExt;
use snafu::Snafu;

#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
enum UiLaunch {
    Open,
    Prewarm,
}
#[cfg(windows)]
impl From<bool> for UiLaunch {
    fn from(prewarm: bool) -> Self {
        if prewarm { Self::Prewarm } else { Self::Open }
    }
}

#[derive(Debug, PartialEq, Eq, Parser)]
#[command(name = "quartz", bin_name = "quartz", version)]
struct Args {
    /// Start from the operating system's autostart entry.
    #[arg(long)]
    autostart: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

fn parse_core_diagnostics(
    value: &str,
) -> Result<quartz_protocol::startup_error::CoreDiagnostics, serde_json::Error> {
    serde_json::from_str(value)
}

#[derive(Debug, PartialEq, Eq, Subcommand)]
enum Command {
    #[command(hide = true)]
    Ui {
        #[arg(long, conflicts_with = "core_error")]
        prewarm: bool,
        #[arg(long)]
        core_error: Option<quartz_protocol::startup_error::CoreErrorCode>,
        #[arg(long, requires = "core_error", value_parser = parse_core_diagnostics)]
        core_diagnostics: Option<quartz_protocol::startup_error::CoreDiagnostics>,
        #[arg(
            long,
            requires = "core_error",
            required_if_eq("core_error", "migration_failed")
        )]
        backup_path: Vec<PathBuf>,
    },
    #[command(flatten)]
    Cli(CliCommand),
}

#[derive(Debug, PartialEq, Eq, Subcommand, strum::IntoStaticStr)]
#[strum(serialize_all = "kebab-case")]
enum CliCommand {
    /// Print stored facts for a calendar date through the core pipe.
    Dump {
        #[arg(long)]
        date: String,
        #[arg(long, value_enum, default_value_t = dump::DumpFormat::Text)]
        format: dump::DumpFormat,
        /// Read the database directly, including when the core is stopped or suspended.
        #[arg(long)]
        offline: bool,
    },
    #[cfg(windows)]
    /// Submit an authenticated external signal using a secret file or stdin.
    Signal(Box<commands::signal::SignalCommand>),
    /// Show core status.
    Status,
    /// Read or update UI preferences.
    Settings {
        #[command(subcommand)]
        command: SettingsCommand,
    },
    /// Generate a year of data in an independent simulation database.
    GenData {
        #[arg(long)]
        db: PathBuf,
        #[arg(long, value_enum, default_value_t = generate_data::Profile::Typical)]
        profile: generate_data::Profile,
        #[arg(long, default_value_t = generate_data::DEFAULT_SEED)]
        seed: u64,
        #[arg(long, default_value_t = generate_data::DEFAULT_DAYS, value_parser = clap::value_parser!(u32).range(1..))]
        days: u32,
    },
    /// Benchmark queries against a simulation database.
    BenchQuery {
        #[arg(long)]
        db: PathBuf,
        #[arg(long, default_value_t = bench_query::DEFAULT_RUNS, value_parser = clap::value_parser!(u32).range(1..))]
        runs: u32,
        #[arg(long, value_enum, default_value_t = bench_query::BenchQueryScope::All)]
        scope: bench_query::BenchQueryScope,
        #[arg(long, value_enum, default_value_t = bench_query::BenchQueryInput::Isolated)]
        input: bench_query::BenchQueryInput,
    },
    /// Restore a database backup while the core is stopped.
    RestoreBackup {
        file: PathBuf,
        /// Replace the current database and discard records written after this backup.
        #[arg(long)]
        yes: bool,
    },
    /// Validate and inspect rules.
    #[command(subcommand)]
    Rules(RulesCommand),
}

#[derive(Debug, PartialEq, Eq, Subcommand, strum::IntoStaticStr)]
#[strum(serialize_all = "kebab-case")]
enum RulesCommand {
    /// Check rule files and the installed rule tree offline.
    Check {
        #[arg(required = true, num_args = 1..)]
        files: Vec<PathBuf>,
    },
}

impl std::fmt::Display for CliCommand {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name: &'static str = self.into();
        formatter.write_str(name)?;
        if let Self::Rules(rules) = self {
            let name: &'static str = rules.into();
            write!(formatter, " {name}")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum LanguageArg {
    Auto,
    #[value(name = "zh-CN")]
    ZhCn,
    En,
}
impl From<LanguageArg> for quartz_protocol::settings::UiLanguageSetting {
    fn from(value: LanguageArg) -> Self {
        match value {
            LanguageArg::Auto => Self::Auto,
            LanguageArg::ZhCn => Self::ZhCn,
            LanguageArg::En => Self::En,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum HourCycleArg {
    Auto,
    H12,
    H24,
}
impl From<HourCycleArg> for quartz_protocol::settings::HourCycleSetting {
    fn from(value: HourCycleArg) -> Self {
        match value {
            HourCycleArg::Auto => Self::Auto,
            HourCycleArg::H12 => Self::H12,
            HourCycleArg::H24 => Self::H24,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum FirstDayOfWeekArg {
    Auto,
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}
impl From<FirstDayOfWeekArg> for quartz_protocol::settings::FirstDayOfWeekSetting {
    fn from(value: FirstDayOfWeekArg) -> Self {
        match value {
            FirstDayOfWeekArg::Auto => Self::Auto,
            FirstDayOfWeekArg::Monday => Self::Monday,
            FirstDayOfWeekArg::Tuesday => Self::Tuesday,
            FirstDayOfWeekArg::Wednesday => Self::Wednesday,
            FirstDayOfWeekArg::Thursday => Self::Thursday,
            FirstDayOfWeekArg::Friday => Self::Friday,
            FirstDayOfWeekArg::Saturday => Self::Saturday,
            FirstDayOfWeekArg::Sunday => Self::Sunday,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Subcommand)]
enum SettingsCommand {
    Get,
    Set {
        /// UI language; auto follows the Windows preferred languages.
        #[arg(long, value_enum)]
        language: Option<LanguageArg>,
        /// Clock format; auto follows Windows regional settings.
        #[arg(long, value_enum)]
        hour_cycle: Option<HourCycleArg>,
        /// Calendar week start; auto follows Windows regional settings.
        #[arg(long, value_enum)]
        first_day_of_week: Option<FirstDayOfWeekArg>,
        #[arg(long, action = clap::ArgAction::Set)]
        prewarm_enabled: Option<bool>,
        #[arg(long, action = clap::ArgAction::Set)]
        resident_enabled: Option<bool>,
        #[arg(long, action = clap::ArgAction::Set)]
        prewarm_on_battery: Option<bool>,
    },
}
impl SettingsCommand {
    #[cfg(any(windows, test))]
    fn into_update(self) -> Option<quartz_protocol::settings::SettingsSetRequest> {
        match self {
            Self::Get => None,
            Self::Set {
                language,
                hour_cycle,
                first_day_of_week,
                prewarm_enabled,
                resident_enabled,
                prewarm_on_battery,
            } => Some(quartz_protocol::settings::SettingsSetRequest {
                selfreg: None,
                autostart: None,
                title_retention: None,
                language: language.map(Into::into),
                hour_cycle: hour_cycle.map(Into::into),
                first_day_of_week: first_day_of_week.map(Into::into),
                resident: resident_enabled.map(|enabled| {
                    quartz_protocol::settings::ResidentUpdate {
                        enabled: Some(enabled.into()),
                    }
                }),
                prewarm: if prewarm_enabled.is_some() || prewarm_on_battery.is_some() {
                    Some(quartz_protocol::settings::PrewarmUpdate {
                        enabled: prewarm_enabled.map(Into::into),
                        on_battery: prewarm_on_battery.map(Into::into),
                    })
                } else {
                    None
                },
            }),
        }
    }

    #[cfg(windows)]
    fn run<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
        self,
        mut client: quartz_pipe::CoreClient<T>,
    ) -> Result<(), quartz_pipe::CallCoreError> {
        let response = match self.into_update() {
            Some(update) => client.call(&update)?,
            None => client.call(&quartz_protocol::settings::SettingsGetRequest {})?,
        };
        let response =
            serde_json::to_value(response).map_err(quartz_pipe::CallCoreError::encode_body)?;
        println!("{response}");
        Ok(())
    }
}

#[derive(Debug, Snafu)]
enum DispatchCommandError {
    #[cfg(windows)]
    #[snafu(display("{source}"))]
    Status { source: quartz_pipe::CallCoreError },
    #[cfg(windows)]
    #[snafu(display("could not access UI settings: {source}"))]
    Settings { source: quartz_pipe::CallCoreError },
    #[snafu(display("{source}"))]
    Dump { source: dump::DumpDayError },
    #[snafu(display("{source}"))]
    Generate {
        source: generate_data::GenerateDataError,
    },
    #[snafu(display("{source}"))]
    Bench {
        source: bench_query::BenchQueryError,
    },
    #[snafu(display("{source}"))]
    CheckRules {
        source: rules_check::CheckRulesError,
    },
    #[cfg(not(windows))]
    #[snafu(display("not implemented yet: {operation}"))]
    NotImplemented { operation: CliCommand },
    #[cfg(windows)]
    #[snafu(display("could not restore database backup: {source}"))]
    Restore {
        source: commands::RestoreBackupCommandError,
    },
    #[cfg(windows)]
    #[snafu(display("{source}"))]
    Signal { source: commands::signal::Error },
}

impl DispatchCommandError {
    fn report(self) -> ExitCode {
        tracing::debug!(error = %self, "command failed");
        eprintln!("{self}");
        ExitCode::FAILURE
    }
}

impl CliCommand {
    fn dispatch(self) -> Result<(), DispatchCommandError> {
        use snafu::ResultExt as _;
        match self {
            #[cfg(windows)]
            Self::Signal(command) => (*command).run().context(SignalSnafu),
            #[cfg(windows)]
            Self::Settings { command } => command
                .run(quartz_pipe::CoreClient::connect().context(SettingsSnafu)?)
                .context(SettingsSnafu),
            #[cfg(windows)]
            Self::Status => {
                ipc::client::print_status(quartz_pipe::CoreClient::connect().context(StatusSnafu)?)
                    .context(StatusSnafu)
            }
            Self::Dump {
                date,
                format,
                offline,
            } => {
                let source = if offline {
                    dump::DumpSource::Offline
                } else {
                    dump::DumpSource::Pipe
                };
                dump::DumpDay::new(&date, format)
                    .run(source)
                    .context(DumpSnafu)
            }
            Self::GenData {
                db,
                profile,
                seed,
                days,
            } => generate_data::GenerateData::new(&db, profile, seed, days)
                .run()
                .context(GenerateSnafu),
            Self::BenchQuery {
                db,
                runs,
                scope,
                input,
            } => bench_query::BenchQuery::new(&db, runs)
                .with_scope(scope)
                .with_input(input)
                .run()
                .context(BenchSnafu),
            Self::Rules(RulesCommand::Check { files }) => {
                rules_check::CheckRulesCommand::new(&files)
                    .run()
                    .context(CheckRulesSnafu)
            }
            #[cfg(windows)]
            Self::RestoreBackup { file, yes } => {
                let confirmation = commands::RestoreConfirmation::from(yes);
                commands::RestoreBackupCommand::new(&file, confirmation)
                    .run()
                    .context(RestoreSnafu)
            }
            #[cfg(not(windows))]
            command => NotImplementedSnafu { operation: command }.fail(),
        }
    }
}

fn main() -> ExitCode {
    #[cfg(windows)]
    if embedding_arguments(std::env::args_os().skip(1)) {
        return platform::CoreProcess::new().run_embedding();
    }
    let args = match Args::try_parse() {
        Ok(args) => args,
        Err(error) => {
            platform::attach_parent_console();
            if error.use_stderr() {
                logging::BootstrapDiagnostic::from_error(&error).report();
                return ExitCode::from(
                    u8::try_from(error.exit_code()).expect("clap uses exit codes zero and two"),
                );
            }
            error.exit();
        }
    };
    match args.command {
        #[cfg(windows)]
        None => platform::CoreProcess::new().run(core::app::Autostart::from(args.autostart)),
        #[cfg(not(windows))]
        None => ExitCode::FAILURE,
        #[cfg(windows)]
        Some(Command::Ui {
            prewarm,
            core_error,
            core_diagnostics,
            backup_path,
        }) => {
            let mut core_error = core_error;
            let _log = match init_ui_diagnostics() {
                Ok(guard) => Some(guard),
                Err(error) => {
                    logging::BootstrapDiagnostic::from_error(&error).report();
                    core_error = core_error.or(Some(
                        quartz_protocol::startup_error::CoreErrorCode::CoreStartFailed,
                    ));
                    None
                }
            };
            let options = if let Some(code) = core_error {
                quartz_ui::RunOptions::CoreError {
                    language: platform::detect_ui_language().code(),
                    error: quartz_protocol::startup_error::CoreError {
                        diagnostics: core_diagnostics.unwrap_or_default(),
                        ..quartz_protocol::startup_error::CoreError::new(code, backup_path)
                    },
                }
            } else {
                match UiLaunch::from(prewarm) {
                    UiLaunch::Prewarm => quartz_ui::RunOptions::Prewarm {
                        language: platform::detect_ui_language().code(),
                    },
                    UiLaunch::Open => quartz_ui::RunOptions::Open {
                        language: platform::detect_ui_language().code(),
                    },
                }
            };
            LaunchUiCommand::new(options).run()
        }
        #[cfg(not(windows))]
        Some(Command::Ui { .. }) => ExitCode::FAILURE,
        Some(Command::Cli(command)) => {
            platform::attach_parent_console();
            if let Err(error) = logging::init() {
                logging::BootstrapDiagnostic::from_error(&error).report();
                return ExitCode::FAILURE;
            }
            match command.dispatch() {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => error.report(),
            }
        }
    }
}

#[cfg(any(windows, test))]
fn embedding_arguments(arguments: impl IntoIterator<Item = std::ffi::OsString>) -> bool {
    let arguments: Vec<_> = arguments.into_iter().collect();
    !arguments.is_empty()
        && arguments
            .iter()
            .all(|argument| argument.eq_ignore_ascii_case("-Embedding"))
}

#[cfg(windows)]
#[derive(Debug, Snafu)]
enum StartUiError {
    #[snafu(display("could not resolve UI data directory"))]
    UiDataDirectory {
        source: data_directory::ResolveDataDirectoryError,
    },
    #[snafu(display("{source}"))]
    UiInitLog { source: logging::InitFileLogError },
}

#[cfg(windows)]
fn init_ui_diagnostics() -> Result<logging::FileLogGuard, StartUiError> {
    let directory = data_directory::DataDirectory::resolve().context(UiDataDirectorySnafu)?;
    directory
        .init_file_log(logging::LogTarget::Ui)
        .context(UiInitLogSnafu)
}

#[cfg(windows)]
struct LaunchUiCommand {
    options: quartz_ui::RunOptions,
}
#[cfg(windows)]
impl LaunchUiCommand {
    fn new(options: quartz_ui::RunOptions) -> Self {
        Self { options }
    }
    fn run(self) -> ExitCode {
        let options = self.options;
        tracing::info!(?options, "UI started");
        match options.run() {
            Ok(()) => {
                tracing::info!("UI stopped");
                ExitCode::SUCCESS
            }
            Err(error) => {
                tracing::error!(?error, "UI failed");
                ExitCode::FAILURE
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::error::ErrorKind;

    use super::*;

    #[test]
    fn startup_diagnostics_round_trip_through_the_ui_command_line() {
        let args = Args::try_parse_from([
            "quartz",
            "ui",
            "--core-error",
            "other_session",
            "--core-diagnostics",
            r#"{"session_id":2,"session_name":"lin@DESKTOP-Q7"}"#,
        ])
        .expect("diagnostic arguments");
        let Some(Command::Ui {
            core_diagnostics: Some(diagnostics),
            ..
        }) = args.command
        else {
            panic!("UI diagnostics");
        };
        assert_eq!(diagnostics.session_id, Some(2));
        assert_eq!(diagnostics.session_name.as_deref(), Some("lin@DESKTOP-Q7"));
        assert!(
            Args::try_parse_from([
                "quartz",
                "ui",
                "--core-error",
                "other_session",
                "--core-diagnostics",
                "broken"
            ])
            .is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn missing_core_dump_reports_nonzero_with_offline_hint() {
        use platform::windows::ipc::{CoreClient, PipeName};
        let name = PipeName::for_test(windows::core::GUID::new().expect("absent test pipe"));
        let mut output = Vec::new();
        let error = dump::DumpDay::new("2025-01-02", dump::DumpFormat::Text)
            .write_pipe(
                CoreClient::connect_named(&name, quartz_protocol::HelloRole::Cli),
                &jiff::tz::TimeZone::UTC,
                &mut output,
            )
            .map_err(|source| DispatchCommandError::Dump { source })
            .expect_err("missing core fails dump");
        assert!(error.to_string().contains("--offline"));
        assert_eq!(error.report(), ExitCode::FAILURE);
        assert!(output.is_empty());
    }

    #[test]
    fn embedding_entry_accepts_only_com_launch_arguments() {
        let args = |values: &[&str]| {
            values
                .iter()
                .map(std::ffi::OsString::from)
                .collect::<Vec<_>>()
        };
        assert!(embedding_arguments(args(&["-Embedding"])));
        assert!(embedding_arguments(args(&["-Embedding", "-embedding"])));
        for values in [
            vec![],
            vec!["--Embedding"],
            vec!["-Embedding", "ui"],
            vec!["-Embedding", "--autostart"],
        ] {
            assert!(!embedding_arguments(args(&values)));
        }
    }
    #[test]
    fn parses_every_command_and_key_flags() {
        for (args, expected) in [
            (
                vec![],
                Args {
                    autostart: false,
                    command: None,
                },
            ),
            (
                vec!["--autostart", "ui", "--prewarm"],
                Args {
                    autostart: true,
                    command: Some(Command::Ui {
                        prewarm: true,
                        core_error: None,
                        core_diagnostics: None,
                        backup_path: vec![],
                    }),
                },
            ),
            (
                vec![
                    "ui",
                    "--core-error",
                    "migration_failed",
                    "--backup-path",
                    "C:/数据/backup with spaces.db",
                ],
                Args {
                    autostart: false,
                    command: Some(Command::Ui {
                        prewarm: false,
                        core_error: Some(
                            quartz_protocol::startup_error::CoreErrorCode::MigrationFailed,
                        ),
                        core_diagnostics: None,
                        backup_path: vec![PathBuf::from("C:/数据/backup with spaces.db")],
                    }),
                },
            ),
            (
                vec![
                    "dump",
                    "--date",
                    "2026-11-16",
                    "--format",
                    "json",
                    "--offline",
                ],
                Args {
                    autostart: false,
                    command: Some(Command::Cli(CliCommand::Dump {
                        date: "2026-11-16".into(),
                        format: dump::DumpFormat::Json,
                        offline: true,
                    })),
                },
            ),
            (
                vec!["status"],
                Args {
                    autostart: false,
                    command: Some(Command::Cli(CliCommand::Status)),
                },
            ),
            (
                vec![
                    "gen-data",
                    "--db",
                    "simulation.db",
                    "--profile",
                    "heavy",
                    "--seed",
                    "0",
                    "--days",
                    "3",
                ],
                Args {
                    autostart: false,
                    command: Some(Command::Cli(CliCommand::GenData {
                        db: "simulation.db".into(),
                        profile: generate_data::Profile::Heavy,
                        seed: 0,
                        days: 3,
                    })),
                },
            ),
            (
                vec![
                    "bench-query",
                    "--db",
                    "simulation.db",
                    "--scope",
                    "pipeline",
                    "--input",
                    "prepared",
                ],
                Args {
                    autostart: false,
                    command: Some(Command::Cli(CliCommand::BenchQuery {
                        db: "simulation.db".into(),
                        runs: bench_query::DEFAULT_RUNS,
                        scope: bench_query::BenchQueryScope::Pipeline,
                        input: bench_query::BenchQueryInput::Prepared,
                    })),
                },
            ),
            (
                vec!["restore-backup", "backup.db", "--yes"],
                Args {
                    autostart: false,
                    command: Some(Command::Cli(CliCommand::RestoreBackup {
                        file: "backup.db".into(),
                        yes: true,
                    })),
                },
            ),
            (
                vec!["rules", "check", "a.yml", "b.yml"],
                Args {
                    autostart: false,
                    command: Some(Command::Cli(CliCommand::Rules(RulesCommand::Check {
                        files: vec!["a.yml".into(), "b.yml".into()],
                    }))),
                },
            ),
            (
                vec![
                    "settings",
                    "set",
                    "--language",
                    "zh-CN",
                    "--hour-cycle",
                    "h12",
                    "--first-day-of-week",
                    "sunday",
                    "--resident-enabled",
                    "false",
                    "--prewarm-enabled",
                    "true",
                ],
                Args {
                    autostart: false,
                    command: Some(Command::Cli(CliCommand::Settings {
                        command: SettingsCommand::Set {
                            language: Some(LanguageArg::ZhCn),
                            hour_cycle: Some(HourCycleArg::H12),
                            first_day_of_week: Some(FirstDayOfWeekArg::Sunday),
                            resident_enabled: Some(false),
                            prewarm_enabled: Some(true),
                            prewarm_on_battery: None,
                        },
                    })),
                },
            ),
        ] {
            assert_eq!(
                Args::try_parse_from(std::iter::once("quartz").chain(args.iter().copied()))
                    .expect("valid command arguments"),
                expected,
                "{args:?}"
            );
        }
        let args = Args::try_parse_from(["quartz", "settings", "set", "--language", "auto"])
            .expect("language update");
        let Some(Command::Cli(CliCommand::Settings { command })) = args.command else {
            panic!("settings command")
        };
        let update = command.into_update().expect("update");
        assert!(update.prewarm.is_none());
        assert!(update.resident.is_none());
    }

    #[test]
    fn invalid_arguments_fail_with_exit_code_two() {
        for args in [
            vec!["--unknown"],
            vec!["native-host"],
            vec!["dump"],
            vec!["ui", "--core-error", "migration_failed"],
            vec!["ui", "--core-error", "other_session", "--prewarm"],
            vec!["settings", "set", "--language", "fr"],
            vec!["gen-data", "--db", "simulation.db", "--days", "0"],
            vec!["restore-backup", "--yes"],
        ] {
            let error = Args::try_parse_from(std::iter::once("quartz").chain(args.iter().copied()))
                .expect_err("invalid arguments must fail");
            assert_eq!(error.exit_code(), 2, "{args:?}");
        }
    }

    #[test]
    fn help_and_version_are_structured_clap_results() {
        for (arg, kind) in [
            ("--help", ErrorKind::DisplayHelp),
            ("--version", ErrorKind::DisplayVersion),
        ] {
            let Err(source) = Args::try_parse_from(["quartz", arg]) else {
                panic!("expected clap output for {arg}");
            };
            assert_eq!(source.kind(), kind, "clap diagnostic for {arg}");
            assert_eq!(source.exit_code(), 0, "exit code for {arg}");
            if arg == "--help" {
                let help = source.to_string();
                assert!(
                    !help.contains("native-host"),
                    "host command exposed in help: {help}"
                );
                assert!(!help.contains("prewarm"), "prewarm exposed in help: {help}");
                assert!(!help.contains("  ui"), "UI command exposed in help: {help}");
                assert!(
                    help.contains("rules"),
                    "rules command absent from help: {help}"
                );
            }
        }
    }
}
