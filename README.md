# buttplug-mixer

Lets several Buttplug/Intiface programs drive the same toys at once. It looks
like Intiface Central to each program and is the only client of the real one. A
terminal interface picks, per toy, how their commands are combined.

## Status

It runs, but it has never been tested against real toys or a real Intiface
Central. Every test drives a fake server built from the same Buttplug
libraries. Spec v3 programs are tested with raw protocol messages, not with
the C# or JavaScript client libraries. Try it with toys you can stop by hand,
and please report what happens.

## Run it

1. Start Intiface Central with its server on the default port, 12345.
2. Start the mixer:

   ```sh
   buttplug-mixer
   ```

3. Point each program at `ws://127.0.0.1:12346` instead of 12345.

The mixer connects to Intiface Central, scans for toys for 10 seconds, and
shows each program the toys it found. When the connection drops it keeps
trying every 2 seconds. Programs stay connected meanwhile, but see no toys
until it is back.

### The terminal interface

```text
 TOY                  MODE            OUTPUT
▸Edge                 ◂ strongest ▸   ▂▃▅▇▇▅▃▂
 Nora                   latest        ▁▁▁▂▂▁▁▁

 Edge, incoming
  haptics-bridge       ▁▁▅▇▇▅▁▁       70%
  scriptplayer         ▂▃▃▃▃▃▃▂       35%

 ↑↓ toy   ←→ mode   tab programs   q quit
 upstream: connected to the real server
```

- `↑` `↓` select a toy, `←` `→` change its mode.
- `Tab` moves to the selected toy's programs. There `↑` `↓` select a program
  and `+` `-` move it up or down the priority order.
- `q`, `Esc` or `Ctrl-C` quit.

The graphs show the last 2 seconds of each toy's output and of each program's
level.

### Modes

- **Strongest**: the highest level any program asks for.
- **Latest**: the most recent command wins.
- **Priority**: the highest program in the priority order that has a level
  wins.
- **Add**: the levels added together, capped at the maximum.

A toy starts in Strongest, or in Latest if it only takes positions. A
toy that only takes positions offers only Latest and Priority, since adding
or comparing positions means nothing. A toy with both kinds of output runs its
positions as Latest under Strongest or Add.

A program that sends stop, or disconnects, loses only its own levels.

### Without the interface

```sh
buttplug-mixer --headless
```

This runs the mixer with no interface. It reports the listen address and the
connection to Intiface Central on stderr, and stops on `Ctrl-C` or `SIGTERM`.
Without a terminal, run it this way; the interface refuses to start.

### Options

| Option | Meaning |
| --- | --- |
| `--headless` | Run without the interface |
| `--upstream URL` | Intiface Central's address (default `ws://127.0.0.1:12345`) |
| `--listen ADDR` | Where programs connect (default `127.0.0.1:12346`) |
| `--config PATH` | The config file |
| `-h`, `--help` | Print the help |
| `-V`, `--version` | Print the version |

Options win over the config file.

## Opening it to the network

By default only programs on the same computer can connect. To let programs on
other devices in, listen on all addresses:

```sh
buttplug-mixer --listen 0.0.0.0:12346
```

**Warning:** the Buttplug protocol has no passwords. Anyone who can reach that
port can drive your toys. Only do this on a network you trust.

## The config file

The mixer reads `$XDG_CONFIG_HOME/buttplug-mixer/config.toml`, or
`~/.config/buttplug-mixer/config.toml` when `XDG_CONFIG_HOME` is not set.
Every key is optional; a missing file means the defaults.

```toml
upstream = "ws://127.0.0.1:12345"
listen = "127.0.0.1:12346"

# Program names, highest first. Programs not listed follow in the order
# they connected.
priority = ["scriptplayer", "haptics-bridge"]

# Each toy's mode, by the name Intiface Central gives it.
[modes]
Edge = "strongest"
Nora = "latest"
```

Modes are `strongest`, `latest`, `priority` and `add`. The mixer saves the
file when you change a mode or the priority order in the interface. Saving
rewrites it, so comments are lost. If the file cannot be read as a config, the
mixer stops with an error and never overwrites it.

## What it does not do

- Toys that appear after the scan: the mixer offers them to programs that
  connect later. Programs already connected keep the toys they first saw.
- A level of 0 drops that program's level, so the others take over. A
  position of 0 is kept, since it is a real position.
- Position-with-duration outputs are not passed through.
- Sensors, such as battery level, are not passed through.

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
