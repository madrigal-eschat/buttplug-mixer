# Maintaining buttplug-mixer

This is a Rust binary that will let several Buttplug programs use the same toys
at once. Toward the programs it is a Buttplug server whose devices mirror the
real ones; toward Intiface Central it is an ordinary client. The approved
design, including the open proposals, is in
`docs/superpowers/specs/2026-12-11-buttplug-mixer-design.md`. It is the
authority: do not change its decisions without changing the design first.

## Commands

```sh
cargo fmt                                    # format
cargo fmt --check                            # format check (CI)
cargo clippy --all-targets -- -D warnings    # lint (CI and pre-commit)
rustup run 1.100.1 cargo clippy --all-targets -- -D warnings  # CI's toolchain
cargo test                                   # unit and CLI tests
cargo test <name>                            # one test by name substring
cargo build                                  # binary: target/debug/buttplug-mixer
pre-commit run --all-files                   # every pre-commit hook
cargo llvm-cov --lcov --output-path lcov.info
diff-cover lcov.info --compare-branch=origin/main --fail-under=100
```

Install the hooks once with `pre-commit install`. They run fmt, clippy and the
tests before each commit.

## Layout

- `src/main.rs`: calls `cli::run` with the real arguments and streams.
- `src/cli.rs`: the command line. `run` takes its output streams as arguments
  so the tests can check what it prints; `headless` takes the future that
  stops it.
- `src/config.rs`: the config file, its place and how it is saved.
- `src/mixer.rs`: the modes and the mixing. No I/O: levels in, changes out.
- `src/mirror.rs`: turns the real server's toys into mirror device
  definitions, one per toy, keeping the real device index.
- `src/downstream.rs`: the listener. Each program gets its own Buttplug
  server over the current mirrors; what it sends becomes `ProgramEvent`s.
- `src/upstream.rs`: the one client of the real server.
- `src/daemon.rs`: wires the three together and reconnects upstream. The
  interface reads its `Handle` and sends it `Control`s.
- `src/tui/`: the terminal interface. `app.rs` is the keys, `view.rs` the
  drawing, `activity.rs` the graphs, `mod.rs` the loop.
- `tests/cli.rs`: runs the built binary, on a pseudo-terminal for the
  interface.

## Tests

There is no real hardware in the tests. The fake upstream server in
`downstream::tests` is the mixer's own listener serving made-up toys (`edge`)
and reporting what reaches them, so the upstream, daemon and interface tests
run against it over localhost websockets. Programs are a `buttplug_client`
(spec v4) and raw spec v3 JSON (`V3`). Drawing is checked with ratatui's
`TestBackend`. Tests bind port 0, so they run in parallel.

## Rules

- Write the tests first. Pull requests must keep diff coverage at 100%; the
  shared coverage workflow fails below that.
- Commits follow Conventional Commits; commitlint checks them on pull
  requests. Add no attribution trailers.
- Commit as Madrigal Eschat.
- Choose dependency versions at least seven days old and pin them exactly.
  Pin GitHub Actions and the shared `ci-workflows` workflows to a commit SHA
  with the version in a trailing comment, never `@main`.

## Releases

semantic-release runs on every push to `main`. It picks the version from the
commit messages, writes `CHANGELOG.md`, sets the version in `Cargo.toml` and
`Cargo.lock`, tags the release and attaches `buttplug-mixer` binaries for
Linux x86-64 and macOS arm64. Do not edit `CHANGELOG.md` or the version by
hand.
