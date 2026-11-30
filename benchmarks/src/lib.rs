//! Shared startup code for the benchmark servers.
//!
//! Both binaries (`bench-fastapi-rust` and `bench-axum`) take the same command
//! line and build the same `tokio` runtime, so that the only difference
//! between them is the web layer being measured.

use std::fmt;
use std::future::Future;
use std::num::NonZeroUsize;

/// What a benchmark server was asked to do on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerConfig {
    /// TCP port to listen on, on `127.0.0.1`.
    pub port: u16,
    /// Number of runtime worker threads. `1` selects a current-thread
    /// runtime; more selects a multi-thread runtime with that many workers.
    pub threads: NonZeroUsize,
}

/// Why the command line could not be turned into a [`ServerConfig`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgsError {
    /// A flag other than `--port` or `--threads` was given.
    UnknownFlag(String),
    /// A flag was the last argument, with no value after it.
    MissingValue(&'static str),
    /// A flag's value is not a valid number for that flag.
    InvalidValue {
        /// The flag whose value was rejected.
        flag: &'static str,
        /// The text that was given.
        value: String,
    },
    /// A required flag was not given.
    MissingFlag(&'static str),
}

impl fmt::Display for ArgsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFlag(flag) => write!(f, "unknown flag `{flag}`"),
            Self::MissingValue(flag) => write!(f, "flag `{flag}` needs a value"),
            Self::InvalidValue { flag, value } => {
                write!(f, "invalid value `{value}` for `{flag}`")
            }
            Self::MissingFlag(flag) => write!(f, "missing required flag `{flag}`"),
        }
    }
}

impl std::error::Error for ArgsError {}

/// Usage line printed when the command line is wrong.
pub const USAGE: &str = "usage: <server> --port <n> --threads <n>";

/// Parses `--port <n> --threads <n>` (in any order) from `args`, which must
/// not include the program name.
///
/// # Errors
///
/// Returns an [`ArgsError`] for an unknown flag, a flag without a value, a
/// value that is not a valid port or a positive thread count, or a missing
/// flag.
///
/// # Examples
///
/// ```
/// use fastapi_rust_bench::parse_args;
///
/// let args = ["--port", "18000", "--threads", "1"].map(String::from);
/// let config = parse_args(args).unwrap();
/// assert_eq!(config.port, 18000);
/// assert_eq!(config.threads.get(), 1);
/// ```
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<ServerConfig, ArgsError> {
    let mut port = None;
    let mut threads = None;
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--port" => port = Some(parse_value(args.next(), "--port")?),
            "--threads" => threads = Some(parse_value(args.next(), "--threads")?),
            _ => return Err(ArgsError::UnknownFlag(flag)),
        }
    }
    Ok(ServerConfig {
        port: port.ok_or(ArgsError::MissingFlag("--port"))?,
        threads: threads.ok_or(ArgsError::MissingFlag("--threads"))?,
    })
}

fn parse_value<T: std::str::FromStr>(
    value: Option<String>,
    flag: &'static str,
) -> Result<T, ArgsError> {
    let value = value.ok_or(ArgsError::MissingValue(flag))?;
    value
        .parse()
        .map_err(|_| ArgsError::InvalidValue { flag, value })
}

/// Builds the runtime selected by `threads` and runs `server` on it until it
/// finishes.
///
/// A single thread uses `tokio`'s current-thread runtime, which is the fair
/// match for one `uvicorn` worker: one core, one event loop.
///
/// # Errors
///
/// Returns an error if the runtime cannot be created.
///
/// # Examples
///
/// ```
/// use std::num::NonZeroUsize;
/// use fastapi_rust_bench::run_on_runtime;
///
/// let answer = run_on_runtime(NonZeroUsize::MIN, async { 42 }).unwrap();
/// assert_eq!(answer, 42);
/// ```
pub fn run_on_runtime<F: Future>(threads: NonZeroUsize, server: F) -> std::io::Result<F::Output> {
    let runtime = if threads.get() == 1 {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
    } else {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(threads.get())
            .enable_all()
            .build()?
    };
    Ok(runtime.block_on(server))
}

/// Parses the process arguments and exits with a usage message when they are
/// wrong.
///
/// This is the only place in the benchmark servers that exits the process on
/// bad input; it keeps both `main` functions to a few lines.
///
/// # Examples
///
/// ```no_run
/// let config = fastapi_rust_bench::config_from_env_or_exit();
/// println!("listening on port {}", config.port);
/// ```
#[must_use]
pub fn config_from_env_or_exit() -> ServerConfig {
    match parse_args(std::env::args().skip(1)) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("error: {error}\n{USAGE}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn accepts_flags_in_any_order() {
        let config = parse_args(args(&["--threads", "12", "--port", "18001"])).unwrap();
        assert_eq!(
            config,
            ServerConfig {
                port: 18001,
                threads: NonZeroUsize::new(12).unwrap()
            }
        );
    }

    #[test]
    fn rejects_zero_threads() {
        assert_eq!(
            parse_args(args(&["--port", "1", "--threads", "0"])),
            Err(ArgsError::InvalidValue {
                flag: "--threads",
                value: "0".into()
            })
        );
    }

    #[test]
    fn rejects_unknown_flag_missing_value_and_missing_flag() {
        assert_eq!(
            parse_args(args(&["--workers", "2"])),
            Err(ArgsError::UnknownFlag("--workers".into()))
        );
        assert_eq!(
            parse_args(args(&["--port"])),
            Err(ArgsError::MissingValue("--port"))
        );
        assert_eq!(
            parse_args(args(&["--port", "1"])),
            Err(ArgsError::MissingFlag("--threads"))
        );
    }
}
