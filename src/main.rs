//! buttplug-mixer: lets several Buttplug programs drive the same toys at once.
//!
//! Only the command line exists so far. The design is in
//! `docs/superpowers/specs/2026-12-11-buttplug-mixer-design.md`.

use std::io::Write;
use std::process::ExitCode;

const NAME: &str = env!("CARGO_PKG_NAME");
const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "\
Usage: buttplug-mixer [OPTIONS]

Options:
  -h, --help     Print this help
  -V, --version  Print the version

The mixer itself is not built yet.
";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Usage,
    Unknown(String),
}

fn parse(args: impl IntoIterator<Item = String>) -> Command {
    match args.into_iter().next().as_deref() {
        Some("-h" | "--help") => Command::Help,
        Some("-V" | "--version") => Command::Version,
        Some(other) => Command::Unknown(other.to_owned()),
        None => Command::Usage,
    }
}

/// Runs the command line, writing to `out` and `err`, and returns the exit code.
fn run(
    args: impl IntoIterator<Item = String>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> ExitCode {
    let (code, written) = match parse(args) {
        Command::Version => (ExitCode::SUCCESS, writeln!(out, "{NAME} {VERSION}")),
        Command::Help => (
            ExitCode::SUCCESS,
            write!(out, "{NAME} {VERSION}\n\n{USAGE}"),
        ),
        Command::Usage => (ExitCode::from(2), write!(err, "{USAGE}")),
        Command::Unknown(arg) => (
            ExitCode::from(2),
            write!(err, "{NAME}: unknown argument '{arg}'\n\n{USAGE}"),
        ),
    };
    // A closed pipe is not worth a different exit code.
    drop(written);
    code
}

fn main() -> ExitCode {
    run(
        std::env::args().skip(1),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_with(args: &[&str]) -> (ExitCode, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(args.iter().map(|a| a.to_string()), &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn version_prints_name_and_cargo_version() {
        let (code, out, err) = run_with(&["--version"]);
        assert_eq!(code, ExitCode::SUCCESS);
        assert_eq!(
            out,
            format!("buttplug-mixer {}\n", env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(err, "");
    }

    #[test]
    fn short_version_flag_is_accepted() {
        let (code, out, _) = run_with(&["-V"]);
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(out.starts_with("buttplug-mixer "));
    }

    #[test]
    fn help_prints_usage_to_stdout() {
        for flag in ["--help", "-h"] {
            let (code, out, err) = run_with(&[flag]);
            assert_eq!(code, ExitCode::SUCCESS);
            assert!(out.starts_with("buttplug-mixer "));
            assert!(out.contains("Usage: buttplug-mixer [OPTIONS]"));
            assert!(out.contains("--version"));
            assert_eq!(err, "");
        }
    }

    #[test]
    fn no_arguments_prints_usage_to_stderr_and_fails() {
        let (code, out, err) = run_with(&[]);
        assert_eq!(code, ExitCode::from(2));
        assert_eq!(out, "");
        assert!(err.contains("Usage: buttplug-mixer [OPTIONS]"));
    }

    #[test]
    fn unknown_argument_is_reported_and_fails() {
        let (code, out, err) = run_with(&["--frobnicate"]);
        assert_eq!(code, ExitCode::from(2));
        assert_eq!(out, "");
        assert!(err.starts_with("buttplug-mixer: unknown argument '--frobnicate'\n"));
        assert!(err.contains("Usage: buttplug-mixer [OPTIONS]"));
    }
}
