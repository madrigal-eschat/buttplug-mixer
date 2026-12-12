//! buttplug-mixer: lets several Buttplug programs drive the same toys at once.
//!
//! The design is in `docs/superpowers/specs/2026-12-11-buttplug-mixer-design.md`.

use std::process::ExitCode;

fn main() -> ExitCode {
    buttplug_mixer::cli::run(
        std::env::args().skip(1),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
}
