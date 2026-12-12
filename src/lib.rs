//! buttplug-mixer: lets several Buttplug programs drive the same toys at once.
//!
//! The design is in `docs/superpowers/specs/2026-12-11-buttplug-mixer-design.md`
//! and the build plan in `docs/superpowers/plans/2026-12-12-buttplug-mixer.md`.

pub mod cli;
pub mod config;
pub mod daemon;
pub mod downstream;
pub mod mirror;
pub mod mixer;
pub mod tui;
pub mod upstream;
