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

- `src/main.rs`: the command line. So far it only handles `--help` and
  `--version`. `run` takes its output streams as arguments so the tests can
  check what it prints.
- `tests/cli.rs`: runs the built binary.

There is no mixer logic yet. The first task is the throwaway test the design
describes.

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
