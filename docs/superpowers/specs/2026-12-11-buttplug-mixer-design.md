# buttplug-mixer design

Naming: the project avoids "Intiface", a registered trademark of Nonpolynomial
Labs for their apps (see buttplug.io's Intiface ecosystem page). Buttplug names
the library and protocol this project uses.

Status: approved 2026-12-11, including the proposals. Next: the throwaway test.

## Intent

Intiface Central accepts one client at a time. The mixer lets several programs
use the same toys at once.

## Shape

    haptics bridge ──┐
    game router    ──┼──▶ buttplug-mixer ──▶ Intiface Central ──▶ toys
    linux router   ──┘

Toward programs it is a Buttplug server whose devices mirror the real ones.
Toward Intiface Central it is an ordinary client.

## Programs to support first

| Program | Library | Protocol |
|---|---|---|
| Intiface Game Haptics Router (Windows) | C# Buttplug 4.0.0 | v3 |
| linux-game-haptics-router | Rust buttplug 12.0.0 | v4 |
| dev-events-haptics-bridge | Rust buttplug_client 10 | v4 |

Versions come from each project's dependency files. The protocol numbers for the
Rust programs are inferred and untested.

## Mixing modes

Chosen per toy, at run time, in the TUI:

- **Strongest**: remember each program's last level and send the highest.
- **Latest**: the most recent command wins.
- **Priority**: one program overrides the others while it is active.
- **Add**: sum the levels, capped at the maximum.

A program that sends stop, or disconnects, loses only its own levels.

## TUI

     TOY                  MODE            OUTPUT
    ▸Edge (2 motors)      ◂ strongest ▸   ▂▃▅▇▇▅▃▂
     Nora                   latest        ▁▁▁▂▂▁▁▁

     Edge, incoming
      haptics-bridge       ▁▁▅▇▇▅▁▁       70%
      scriptplayer         ▂▃▃▃▃▃▃▂       35%

     ↑↓ toy   ←→ mode   q quit

It shows an activity graph for each incoming program and for the mixed output.

## Approaches considered

- **A. Build on the Buttplug Rust libraries (chosen).** They should handle
  protocol versions and handshakes. Unproven: whether the server library takes
  mirrored devices cleanly.
- **B. Hand-written message relay.** Full control, but we would write and keep
  up the version translation ourselves.

## First task: throwaway test

Before any real work, show that a server built on the library can expose a
mirrored device, that a v3 and a v4 program can both connect to it, and that
commands reach Intiface Central. If it cannot, return to approach B.

## Repository practices

Built the way the other madrigal-eschat projects are, starting from the Rust
templates in `madrigal-eschat/ci-workflows` (`examples/rust-project-ci.yml` and
`examples/rust-releaserc.json`):

- **GitHub Actions:** `ci.yml` calling the shared workflows, each pinned to a
  commit SHA with its version in a comment, never `@main`: `_rust-ci.yml`
  (fmt, check, clippy, test), `_rust-coverage.yml` on pull requests,
  `_commitlint.yml`, `_gitleaks.yml`, `_markdown-lint.yml`, `_prose-lint.yml`,
  `_semrel.yml`, and `_rust-release-assets.yml` for the binary.
- **pre-commit:** fmt, clippy and tests, as in the sibling repos.
- **Commits:** Conventional Commits, checked by commitlint
  (`commitlint.config.mjs`); no attribution trailers. Identity is Madrigal
  Eschat, never the personal one.
- **Releases:** semantic-release (`.releaserc.json`), with the version kept in
  `Cargo.toml` and `Cargo.lock`.
- **Also as siblings have them:** `.editorconfig`, `.markdownlint.jsonc`,
  `.github/dependabot.yml` with its auto-merge workflow, `CODEOWNERS`, `LICENSE`,
  and a `CLAUDE.md` describing the architecture and commands.
- **Tests:** diff coverage must stay at 100% on pull requests, as the shared
  coverage workflow requires.
- Dependency versions must be at least seven days old when chosen.

## Proposals, not yet confirmed

- Each toy's mode is remembered across restarts, in
  `$XDG_CONFIG_HOME/buttplug-mixer/config.toml` (falling back to `~/.config`).
- It listens on localhost by default; opening it to the network is an explicit
  setting, because the protocol has no authentication. The Windows and Linux
  routers will need that setting.
- Default port 12346, beside Intiface Central's 12345.
- Priority order is set in the TUI.
- Outputs that are positions, not strengths, offer only Latest and Priority.
- If Intiface Central disconnects, all levels reset and the mixer reconnects.
