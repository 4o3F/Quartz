//! Developer commands for independent simulation databases and query benchmarks.

mod bench_query;
mod generate_data;
mod simulation;

use clap::{Parser, Subcommand};
use quartz_core::logging;
use quartz_data::{data_directory, query, rules, store};
use snafu::{ResultExt, Snafu};
use std::{path::PathBuf, process::ExitCode};

#[derive(Debug, PartialEq, Eq, Parser)]
#[command(name = "quartz-dev", bin_name = "quartz-dev", version)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, PartialEq, Eq, Subcommand)]
enum Command {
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
}

#[derive(Debug, Snafu)]
enum DispatchCommandError {
    #[snafu(display("{source}"))]
    Generate {
        source: generate_data::GenerateDataError,
    },
    #[snafu(display("{source}"))]
    Bench {
        source: bench_query::BenchQueryError,
    },
}

impl Command {
    fn dispatch(self) -> Result<(), DispatchCommandError> {
        match self {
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
        }
    }
}

fn main() -> ExitCode {
    let args = match Args::try_parse() {
        Ok(args) => args,
        Err(error) => {
            if error.use_stderr() {
                logging::BootstrapDiagnostic::from_error(&error).report();
                return ExitCode::from(
                    u8::try_from(error.exit_code()).expect("clap uses exit codes zero and two"),
                );
            }
            error.exit();
        }
    };
    if let Err(error) = logging::init() {
        logging::BootstrapDiagnostic::from_error(&error).report();
        return ExitCode::FAILURE;
    }
    match args.command.dispatch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::debug!(error = %error, "command failed");
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;

    #[test]
    fn parses_every_command_and_key_flags() {
        for (args, expected) in [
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
                    command: Command::GenData {
                        db: "simulation.db".into(),
                        profile: generate_data::Profile::Heavy,
                        seed: 0,
                        days: 3,
                    },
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
                    command: Command::BenchQuery {
                        db: "simulation.db".into(),
                        runs: bench_query::DEFAULT_RUNS,
                        scope: bench_query::BenchQueryScope::Pipeline,
                        input: bench_query::BenchQueryInput::Prepared,
                    },
                },
            ),
        ] {
            assert_eq!(
                Args::try_parse_from(std::iter::once("quartz-dev").chain(args))
                    .expect("valid command"),
                expected
            );
        }
    }

    #[test]
    fn parses_default_workloads() {
        assert_eq!(
            Args::try_parse_from(["quartz-dev", "gen-data", "--db", "simulation.db"])
                .expect("generation defaults")
                .command,
            Command::GenData {
                db: "simulation.db".into(),
                profile: generate_data::Profile::Typical,
                seed: generate_data::DEFAULT_SEED,
                days: generate_data::DEFAULT_DAYS,
            }
        );
        assert_eq!(
            Args::try_parse_from(["quartz-dev", "bench-query", "--db", "simulation.db"])
                .expect("benchmark defaults")
                .command,
            Command::BenchQuery {
                db: "simulation.db".into(),
                runs: bench_query::DEFAULT_RUNS,
                scope: bench_query::BenchQueryScope::All,
                input: bench_query::BenchQueryInput::Isolated,
            }
        );
    }

    #[test]
    fn invalid_arguments_fail_with_exit_code_two() {
        for args in [
            vec![],
            vec!["--unknown"],
            vec!["status"],
            vec!["gen-data"],
            vec!["gen-data", "--db", "simulation.db", "--days", "0"],
            vec!["gen-data", "--db", "simulation.db", "--profile", "unknown"],
            vec!["bench-query"],
            vec!["bench-query", "--db", "simulation.db", "--runs", "0"],
            vec!["bench-query", "--db", "simulation.db", "--scope", "unknown"],
            vec!["bench-query", "--db", "simulation.db", "--input", "unknown"],
        ] {
            let error = Args::try_parse_from(std::iter::once("quartz-dev").chain(args))
                .expect_err("invalid command");
            assert_eq!(error.exit_code(), 2);
        }
    }

    #[test]
    fn help_and_version_exit_successfully() {
        for (flag, kind) in [
            ("--help", ErrorKind::DisplayHelp),
            ("--version", ErrorKind::DisplayVersion),
        ] {
            let error = Args::try_parse_from(["quartz-dev", flag]).expect_err("clap output");
            assert_eq!(error.kind(), kind);
            assert_eq!(error.exit_code(), 0);
            if flag == "--help" {
                let help = error.to_string();
                assert!(help.contains("gen-data"));
                assert!(help.contains("bench-query"));
            }
        }
    }
}
