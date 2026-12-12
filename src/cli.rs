//! The command line.

use std::fmt::Display;
use std::io::{IsTerminal, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use crate::config::{self, config_path};
use crossterm::event::EventStream;

use crate::daemon::{self, Handle, Link, Settings};
use crate::tui;

const NAME: &str = env!("CARGO_PKG_NAME");
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How long to wait before connecting to the real server again.
const RETRY: Duration = Duration::from_secs(2);
/// How long to scan for toys after connecting to the real server.
const SCAN_FOR: Duration = Duration::from_secs(10);

const USAGE: &str = "\
Usage: buttplug-mixer [OPTIONS]

Options:
      --headless      Run without the terminal interface, reporting to stderr
      --upstream URL  The real server (default ws://127.0.0.1:12345)
      --listen ADDR   Where programs connect (default 127.0.0.1:12346); the
                      protocol has no authentication, so open it with care
      --config PATH   The config file (default
                      $XDG_CONFIG_HOME/buttplug-mixer/config.toml)
  -h, --help          Print this help
  -V, --version       Print the version

With no --headless it runs the terminal interface: ↑↓ toy, ←→ mode, Tab
to the programs, where +/- move one up or down the priority order, q quit.
";

/// Settings given on the command line; they win over the config file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub upstream: Option<String>,
    pub listen: Option<SocketAddr>,
    pub config: Option<PathBuf>,
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Unknown(String),
    Invalid(String),
    Headless(Options),
    Interactive(Options),
}

fn parse(args: impl IntoIterator<Item = String>) -> Command {
    let mut args = args.into_iter();
    let mut opts = Options::default();
    let mut headless = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Command::Help,
            "-V" | "--version" => return Command::Version,
            "--headless" => headless = true,
            "--upstream" | "--listen" | "--config" => {
                let Some(value) = args.next() else {
                    return Command::Invalid(format!("{arg} needs a value"));
                };
                match arg.as_str() {
                    "--upstream" => opts.upstream = Some(value),
                    "--listen" => match value.parse() {
                        Ok(addr) => opts.listen = Some(addr),
                        Err(e) => {
                            return Command::Invalid(format!(
                                "--listen needs an address such as 127.0.0.1:12346: {e}"
                            ));
                        }
                    },
                    _ => opts.config = Some(value.into()),
                }
            }
            _ => return Command::Unknown(arg),
        }
    }
    if headless {
        Command::Headless(opts)
    } else {
        Command::Interactive(opts)
    }
}

/// Runs the command line, writing to `out` and `err`, and returns the exit code.
pub fn run(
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
        Command::Unknown(arg) => (
            ExitCode::from(2),
            write!(err, "{NAME}: unknown argument '{arg}'\n\n{USAGE}"),
        ),
        Command::Invalid(why) => (ExitCode::from(2), write!(err, "{NAME}: {why}\n\n{USAGE}")),
        Command::Headless(opts) => {
            let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
            (runtime.block_on(headless(opts, err, interrupted())), Ok(()))
        }
        Command::Interactive(opts) => (interactive(opts, err), Ok(())),
    };
    // A closed pipe is not worth a different exit code.
    drop(written);
    code
}

/// Loads the config, applies the command-line options and starts the
/// mixer. A failure is reported on `err` and becomes the exit code.
async fn start(opts: Options, err: &mut impl Write) -> Result<Handle, ExitCode> {
    let path = opts.config.or_else(|| {
        config_path(
            std::env::var_os("XDG_CONFIG_HOME"),
            std::env::var_os("HOME"),
        )
    });
    let config = match path.as_deref().map(config::load).transpose() {
        Ok(config) => config.unwrap_or_default(),
        Err(e) => return Err(fail(err, e)),
    };
    let settings = Settings {
        upstream: opts.upstream.unwrap_or_else(|| config.upstream.clone()),
        listen: opts.listen.unwrap_or(config.listen),
        config_path: path,
        retry: RETRY,
        scan_for: SCAN_FOR,
    };
    daemon::start(settings, config)
        .await
        .map_err(|e| fail(err, e))
}

/// Runs the mixer without the interface until `stop` completes, reporting
/// the upstream link on `err`.
async fn headless(opts: Options, err: &mut impl Write, stop: impl Future<Output = ()>) -> ExitCode {
    let handle = match start(opts, err).await {
        Ok(handle) => handle,
        Err(code) => return code,
    };
    let _ = writeln!(err, "{NAME}: listening on {}", handle.listen);
    let mut link = handle.link.clone();
    report(err, &link.borrow_and_update());
    tokio::pin!(stop);
    loop {
        tokio::select! {
            () = &mut stop => break,
            Ok(()) = link.changed() => report(err, &link.borrow_and_update()),
        }
    }
    handle.shutdown().await;
    ExitCode::SUCCESS
}

/// Runs the mixer with the terminal interface on the real terminal.
fn interactive(opts: Options, err: &mut impl Write) -> ExitCode {
    if !std::io::stdout().is_terminal() {
        return fail(
            err,
            "the terminal interface needs a terminal; use --headless to run without it",
        );
    }
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    runtime.block_on(async {
        let handle = match start(opts, err).await {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        // Raw mode and the alternate screen, restored on exit and on panic.
        let mut terminal = ratatui::init();
        let result = tui::run(&mut terminal, &handle, EventStream::new()).await;
        ratatui::restore();
        handle.shutdown().await;
        result.map_or_else(|e| fail(err, e), |()| ExitCode::SUCCESS)
    })
}

fn report(err: &mut impl Write, link: &Link) {
    let _ = writeln!(err, "{NAME}: upstream: {link}");
}

fn fail(err: &mut impl Write, e: impl Display) -> ExitCode {
    let _ = writeln!(err, "{NAME}: {e}");
    ExitCode::from(1)
}

/// Completes on SIGINT (Ctrl-C) or SIGTERM.
async fn interrupted() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("a SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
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

    fn parsed(args: &[&str]) -> Command {
        parse(args.iter().map(|a| a.to_string()))
    }

    #[test]
    fn headless_takes_its_options() {
        assert_eq!(
            parsed(&[
                "--headless",
                "--upstream",
                "ws://box:1",
                "--listen",
                "0.0.0.0:4000",
                "--config",
                "/tmp/c.toml"
            ]),
            Command::Headless(Options {
                upstream: Some("ws://box:1".into()),
                listen: Some("0.0.0.0:4000".parse().unwrap()),
                config: Some("/tmp/c.toml".into()),
            })
        );
        assert_eq!(
            parsed(&["--headless"]),
            Command::Headless(Options::default())
        );
    }

    #[test]
    fn options_without_headless_run_the_terminal_interface() {
        assert_eq!(
            parsed(&["--listen", "127.0.0.1:1"]),
            Command::Interactive(Options {
                listen: Some("127.0.0.1:1".parse().unwrap()),
                ..Options::default()
            })
        );
    }

    #[test]
    fn option_values_are_checked() {
        assert_eq!(
            parsed(&["--headless", "--upstream"]),
            Command::Invalid("--upstream needs a value".into())
        );
        let prefix = "--listen needs an address such as 127.0.0.1:12346: ";
        assert!(matches!(
            parsed(&["--listen", "nowhere"]),
            Command::Invalid(why) if why.starts_with(prefix)
        ));
        let (code, _, err) = run_with(&["--config"]);
        assert_eq!(code, ExitCode::from(2));
        assert!(
            err.starts_with("buttplug-mixer: --config needs a value\n"),
            "{err}"
        );
    }

    #[test]
    fn help_lists_the_options() {
        let (_, out, _) = run_with(&["--help"]);
        for option in [
            "--headless",
            "--upstream URL",
            "--listen ADDR",
            "--config PATH",
        ] {
            assert!(out.contains(option), "{option}");
        }
    }

    async fn headless_for(opts: Options, run_for: Duration) -> (ExitCode, String) {
        let mut err = Vec::new();
        let code = headless(opts, &mut err, tokio::time::sleep(run_for)).await;
        (code, String::from_utf8(err).unwrap())
    }

    #[tokio::test]
    async fn headless_reports_the_link_until_stopped() {
        let fake = crate::downstream::tests::start(&[crate::downstream::tests::edge(7)]).await;
        let dir = tempfile::tempdir().unwrap();
        let opts = Options {
            upstream: Some(format!("ws://{}", fake.addr)),
            listen: Some("127.0.0.1:0".parse().unwrap()),
            config: Some(dir.path().join("config.toml")),
        };
        let (code, err) = headless_for(opts, Duration::from_millis(500)).await;
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(err.contains("listening on 127.0.0.1:"), "{err}");
        assert!(
            err.contains("upstream: connected to buttplug-mixer"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn headless_reports_a_server_it_cannot_reach() {
        let dir = tempfile::tempdir().unwrap();
        let opts = Options {
            upstream: Some("ws://127.0.0.1:1".into()),
            listen: Some("127.0.0.1:0".parse().unwrap()),
            config: Some(dir.path().join("config.toml")),
        };
        let (code, err) = headless_for(opts, Duration::from_millis(300)).await;
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(err.contains("upstream: connecting"), "{err}");
        assert!(
            err.contains("upstream: down (cannot connect to ws://127.0.0.1:1"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn headless_reports_a_busy_port() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = taken.local_addr().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let opts = Options {
            upstream: None,
            listen: Some(addr),
            config: Some(dir.path().join("config.toml")),
        };
        let (code, err) = headless_for(opts, Duration::ZERO).await;
        assert_eq!(code, ExitCode::from(1));
        assert!(
            err.starts_with(&format!("buttplug-mixer: cannot listen on {addr}")),
            "{err}"
        );
    }

    #[tokio::test]
    async fn headless_reports_a_broken_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "listen = [").unwrap();
        let opts = Options {
            config: Some(path),
            ..Options::default()
        };
        let (code, err) = headless_for(opts, Duration::ZERO).await;
        assert_eq!(code, ExitCode::from(1));
        assert!(err.starts_with("buttplug-mixer: cannot parse"), "{err}");
    }

    #[tokio::test]
    async fn headless_uses_the_config_addresses() {
        let fake = crate::downstream::tests::start(&[]).await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let config = format!(
            "upstream = \"ws://{}\"\nlisten = \"127.0.0.1:0\"\n",
            fake.addr
        );
        std::fs::write(&path, config).unwrap();
        let opts = Options {
            config: Some(path),
            ..Options::default()
        };
        let (_, err) = headless_for(opts, Duration::from_millis(500)).await;
        assert!(err.contains("upstream: connected"), "{err}");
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
    fn no_arguments_run_the_terminal_interface() {
        assert_eq!(parsed(&[]), Command::Interactive(Options::default()));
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
