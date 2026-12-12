# buttplug-mixer

Lets several Buttplug/Intiface programs drive the same toys at once. It looks
like Intiface Central to each program and is the only client of the real one. A
terminal interface picks, per toy, how their commands are combined.

## Status

Not built yet. The binary only answers `--help` and `--version`. See
[the design](docs/superpowers/specs/2026-12-11-buttplug-mixer-design.md) for
what comes next.

## Build

```sh
cargo build --release
./target/release/buttplug-mixer --version
```

Releases on GitHub carry binaries for Linux x86-64 and macOS arm64.

## License

Apache-2.0. See [LICENSE](LICENSE).

Not affiliated with Nonpolynomial Labs. Intiface® is their registered trademark,
so it is not used in this project's name; Buttplug is the library and protocol.
