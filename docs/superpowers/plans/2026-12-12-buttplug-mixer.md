# buttplug-mixer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the mixer the design describes: a Buttplug server for several
programs at once, whose devices mirror Intiface Central's, mixing their
commands per toy and sending the result upstream, with a terminal interface.

**Architecture:** Approach A, as the throwaway test proved it
(`spike/mirror/REPORT.md` on `spike-mirror`). The mixer is one
`buttplug_client` client of the real server. Each program connection gets its
own `ButtplugServer` and device manager holding "simulated" mirror devices; its
`output_observation_stream` gives that program's output commands in device
steps. A pure `Mixer` combines them per toy and feature; the changes go upstream
with `run_output`. A ratatui interface reads and steers the shared state.

**Tech Stack:** Rust 2024, tokio, `buttplug_server` 12.0.2, `buttplug_client`
11.0.1, `buttplug_core` 11.0.2, `buttplug_server_device_config` 12.0.1,
`buttplug_transport_websocket_tungstenite` 12.0.0, tokio-tungstenite, serde and
toml, ratatui with crossterm.

**Spec:** `docs/superpowers/specs/2026-12-11-buttplug-mixer-design.md`

## Global Constraints

- The design is the authority, including its proposals; this plan changes none
  of its decisions.
- Default port 12346; listen on localhost unless the user sets another address.
- Config at `$XDG_CONFIG_HOME/buttplug-mixer/config.toml`, falling back to
  `~/.config/buttplug-mixer/config.toml`.
- Modes: Strongest, Latest, Priority, Add (capped at the maximum). Position
  outputs offer only Latest and Priority.
- A program that sends stop or disconnects loses only its own levels.
- If the upstream server disconnects, all levels reset and the mixer reconnects.
- TUI keys from the design sketch: `↑↓` toy, `←→` mode, `q` quit.
- Programs to support: v3 (C# Buttplug 4.0.0) and v4 (Rust buttplug 12,
  buttplug_client 10).
- Dependencies at least seven days old, pinned with `=`. One exception the user
  accepted: serde 1.0.230 (1.0.229 is yanked).
- Every PR: 100% diff coverage, fmt, clippy `-D warnings`, Conventional
  Commits, no attribution trailers, commits as Madrigal Eschat.

## Stack

Each part is one pull request on its own slash-free branch, based on the one
before. Part 1 targets `feat-scaffold` (PR #1).

| Part | Branch | Does |
|---|---|---|
| 1 | `mixer-01-plan` | this plan; CI also runs on pull requests to stack branches |
| 2 | `mixer-02-mixing` | pure mixing logic |
| 3 | `mixer-03-config` | config file, remembered modes and priority |
| 4 | `mixer-04-downstream` | mirror devices, listener, one server per program |
| 5 | `mixer-05-upstream` | client of the real server, toy descriptions, output |
| 6 | `mixer-06-daemon` | wiring, reconnect and reset, `--headless`, end-to-end test |
| 7 | `mixer-07-tui` | TUI shell: toy list, mode keys, persistence |
| 8 | `mixer-08-activity` | activity graphs, incoming programs, priority keys |
| 9 | `mixer-09-docs` | README and CLAUDE.md brought up to date |

The suggested order had the upstream client before the listener. This plan
swaps them: the listener, given hand-made mirror descriptions, is a fake
upstream server, so Part 5's tests need no extra test server.

## Decisions

These settle what the design leaves open.

1. **Toys that appear after start: rebuild for new connections.** Each program
   connection's device manager fixes its simulated devices when it is built (the
   library reads them once, in `add_simulated_devices_if_configured`). So the
   mirror set is rebuilt whenever the upstream device list changes (device
   added, removed, or a reconnect); programs that connect afterwards see the new
   set, and programs already connected keep the set they connected with until
   they reconnect. Commands for a toy that has gone are dropped. The README
   says so.
2. **Stop and zero.** The observation stream turns stop, and disconnect, into
   level 0, so the mixer cannot tell stop from "set to 0". For level outputs a
   0 removes that program's level for that output. For position outputs a value
   is kept (0 is a position) until the program disconnects.
3. **Priority** is one order of program names (the `ClientName` each program
   sends), kept in the config. Programs not in the list rank after those in it,
   in the order they connected. A program is active on an output while it has a
   level there. The TUI moves the selected program up or down.
4. **Strongest** compares magnitudes; **Add** sums values and clamps to the
   output's step range. With no levels a level output goes to 0, clamped into
   its range; a position output keeps its last position.
5. **Mixed toys.** The mode is per toy. On a toy with position and level
   outputs, the position outputs use Latest when the toy's mode is Strongest or
   Add. A toy whose outputs are all positions offers only Latest and Priority.
6. **Default mode** for a toy with no remembered mode: Strongest, or Latest for
   an all-position toy.
7. **Upstream scan.** On each upstream connection the mixer asks for a scan and
   stops it after 10 seconds, so toys switched on in that window are picked up.
   Later toys arrive through the upstream `DeviceAdded` event when Intiface
   Central scans on its own.
8. **Linear `HwPositionWithDuration` outputs are not mirrored.** The observation
   stream carries the position but not the duration, so they cannot be
   forwarded faithfully. Programs see the toy's other outputs only.
9. **Sensors are not mirrored.** Programs see no inputs (battery, pressure).
10. **The library teardown event** (a v4 `DeviceList` after `server.shutdown()`
    that cannot be converted for v3): the connection stops forwarding server
    events before it shuts the server down, so the event is never serialised.
11. **Saving the config** rewrites the whole file from the parsed settings, so
    comments in it are lost. A config that does not parse stops the mixer with
    a message instead of being overwritten.
12. **Command line.** Options `--upstream URL`, `--listen ADDR`, `--config PATH`
    override the config. Part 6 adds `--headless`; until Part 7, running with no
    option prints the usage. From Part 7 no option runs the TUI.
13. **When upstream is down** the listener stays open. New programs see no toys;
    commands are mixed but not sent; on reconnect every level is reset.
14. **CI on stack branches.** `ci.yml` limited `pull_request` to `main`, so no
    check would run on a stacked PR. Part 1 drops that filter. The coverage job
    already compares against `github.base_ref`, the parent branch.

## Review Focus

1. A program that disconnects without sending stop (crash, closed window): its
   levels must go, others' stay. Part 4 and Part 6 tests close the socket
   without stop.
2. Two programs with the same `ClientName` (two copies of one tool): both are
   tracked separately and share a priority rank. Part 2 test
   `same_name_clients_are_separate`.
3. Intiface Central restarted while programs are connected: the mixer must not
   crash, must reconnect, and must not replay old levels. Part 6 test
   `upstream_restart_resets_levels`.
4. A config file the user broke by hand: the mixer must say what is wrong and
   not overwrite it. Part 3 test `bad_toml_is_an_error_and_file_is_kept`.
5. Port 12346 already in use: the mixer must exit with a message naming the
   address, not panic. Part 6 test `listen_address_in_use_is_reported`.

---

## Part 1: plan (`mixer-01-plan`)

### Task 1.1: Plan and CI trigger

**Files:**

- Create: `docs/superpowers/plans/2026-12-12-buttplug-mixer.md`
- Modify: `.github/workflows/ci.yml` (`on.pull_request`)

- [ ] **Step 1:** Write this plan.
- [ ] **Step 2:** In `ci.yml`, change `pull_request: branches: [main]` to a bare
  `pull_request:`.
- [ ] **Step 3:** `pre-commit run --all-files`; expect every hook to pass.
- [ ] **Step 4:** Commit `docs: add the implementation plan` and
  `ci: run the checks on pull requests to any branch`.

## Part 2: pure mixing (`mixer-02-mixing`)

No buttplug types: the mixer knows outputs by toy index, feature index and the
output type's name (`"Vibrate"`, `"Position"`, as `OutputType`'s `Display`
gives it).

### Task 2.1: Modes and output classes

**Files:** Create `src/mixer.rs` (with `#[cfg(test)] mod tests`); modify
`src/main.rs` (`mod mixer;`).

**Interfaces (produces):**

```rust
pub enum Mode { Strongest, Latest, Priority, Add }   // Copy, Eq, Hash, Debug
impl Mode {
    pub const ALL: [Mode; 4];
    pub fn label(self) -> &'static str;               // "strongest", ...
    pub fn next(self, allowed: &[Mode]) -> Mode;      // wraps; unknown -> allowed[0]
    pub fn prev(self, allowed: &[Mode]) -> Mode;
}
pub enum OutputClass { Level, Position }
impl OutputClass {
    pub fn of(output_type: &str) -> OutputClass;      // "Position" -> Position
    pub fn modes(self) -> &'static [Mode];            // Position: [Latest, Priority]
}
```

- [ ] **Step 1: Failing tests:** `next_wraps_round_all_modes` (Strongest →
  Latest → Priority → Add → Strongest), `prev_is_the_reverse`,
  `position_offers_only_latest_and_priority`, `next_from_a_disallowed_mode_goes_to_the_first_allowed`
  (`Mode::Add.next(OutputClass::Position.modes()) == Mode::Latest`),
  `labels_are_lowercase_names`.
- [ ] **Step 2:** `cargo test mixer`; expect compile failure.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test mixer`; expect pass.
- [ ] **Step 5:** Commit `feat(mixer): add the mixing modes and output classes`.

### Task 2.2: The mixer

**Files:** Modify `src/mixer.rs`.

**Interfaces (produces):**

```rust
pub type ClientId = u64;
pub type ToyIndex = u32;
pub struct OutputKey { pub toy: ToyIndex, pub feature: u32, pub output: String } // Clone, Eq, Hash, Ord
pub struct OutputSpec { pub key: OutputKey, pub range: RangeInclusive<i32> }
pub struct ToySpec { pub index: ToyIndex, pub name: String, pub outputs: Vec<OutputSpec> }
pub struct Change { pub key: OutputKey, pub value: i32 }            // Debug, PartialEq
pub struct Mixer;
impl Mixer {
    pub fn new() -> Self;
    pub fn set_toys(&mut self, toys: Vec<ToySpec>, mode_of: impl Fn(&str) -> Option<Mode>);
    pub fn modes_for(&self, toy: ToyIndex) -> &'static [Mode];
    pub fn mode(&self, toy: ToyIndex) -> Option<Mode>;
    pub fn set_mode(&mut self, toy: ToyIndex, mode: Mode) -> Vec<Change>;
    pub fn priority(&self) -> &[String];
    pub fn set_priority(&mut self, order: Vec<String>) -> Vec<Change>;
    pub fn connect(&mut self, client: ClientId, name: &str);
    pub fn set_level(&mut self, client: ClientId, key: &OutputKey, value: i32) -> Vec<Change>;
    pub fn disconnect(&mut self, client: ClientId) -> Vec<Change>;
    pub fn reset_levels(&mut self);
}
```

`set_toys` keeps the levels and last-sent values of outputs that still exist
and drops the rest (Decision 1). It takes each toy's mode from `mode_of(name)`,
else the current mode, else the default (Decision 6), coerced into
`modes_for`. A `Change` is returned only when the mixed value differs from the
last one sent for that output. Keys for unknown toys or outputs, and unknown
clients, are ignored.

- [ ] **Step 1: Failing tests**, each on a toy "Edge" index 0 with
  `Vibrate` features 0 and 1 (range 0..=20) and a toy "Stroker" index 1 with
  one `Position` feature (range 0..=100):
  - `strongest_sends_the_highest_level`: A 5, B 12 → changes 5 then 12; A 15 →
    15; B 3 → none (still 15).
  - `latest_sends_the_most_recent`: A 5, B 12, A 7 → 5, 12, 7.
  - `priority_follows_the_order_while_active`: order `["b","a"]`; A 5 → 5;
    B 12 → 12; A 15 → none; B 0 → 15.
  - `priority_ranks_unlisted_programs_by_connection_order`.
  - `add_sums_and_caps_at_the_maximum`: A 12, B 12 → 12, 20.
  - `stop_drops_only_that_programs_level`: Strongest, A 5, B 12, B 0 → 5.
  - `latest_falls_back_when_the_latest_program_stops`: A 5, B 12, B 0 → 5.
  - `disconnect_drops_every_level_of_that_program`: two features, A on both,
    B on one, A disconnects → changes for both features to B's level or 0.
  - `features_are_mixed_independently`.
  - `position_keeps_zero_as_a_level`: Latest on Stroker, A 50, B 0 → 50, 0.
  - `position_uses_latest_when_the_toy_mode_is_strongest` (mixed toy).
  - `all_position_toy_offers_two_modes`: `modes_for(1) == [Latest, Priority]`;
    `set_mode(1, Add)` leaves Latest.
  - `changing_mode_remixes`: Strongest A 5 B 12 (12), Latest with A last → 5.
  - `same_name_clients_are_separate`: two clients named "a"; one disconnects;
    the other's level stays.
  - `unchanged_mix_sends_nothing`; `unknown_output_is_ignored`.
  - `reset_levels_forgets_levels_and_last_values`: after reset, A 5 → 5 again.
  - `set_toys_keeps_levels_of_remaining_outputs_and_takes_remembered_modes`.
- [ ] **Step 2:** `cargo test mixer`; expect failures.
- [ ] **Step 3:** Implement. Per output keep `HashMap<ClientId, (i32, u64)>`
  (value and a sequence number from a counter bumped on every `set_level`) and
  the last value sent. Priority rank of a client: its name's position in the
  order, else `order.len()` plus its connection sequence.
- [ ] **Step 4:** `cargo test`; expect pass. `cargo clippy --all-targets -- -D warnings`.
- [ ] **Step 5:** Commit `feat(mixer): mix per-program levels for each toy output`.

### Task 2.3: Snapshot for the interface

**Interfaces (produces):**

```rust
pub struct ProgramLevel { pub client: ClientId, pub name: String, pub level: f64 } // 0.0..=1.0
pub struct ToyView { pub index: ToyIndex, pub name: String, pub mode: Mode,
                     pub modes: &'static [Mode], pub output: f64, pub programs: Vec<ProgramLevel> }
impl Mixer { pub fn snapshot(&self) -> Vec<ToyView>; }   // toys by index; programs by client id
```

A level as a fraction is the largest over the toy's outputs of
`|value| / max(|start|, |end|)`; `output` is the same for the mixed values.
Programs with no level on a toy are left out of its list.

- [ ] **Step 1: Failing tests** `snapshot_shows_levels_as_fractions` (A 10 of
  20 → 0.5; output 0.5) and `snapshot_lists_only_programs_with_levels`.
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat(mixer): add a snapshot of toys and programs`.

## Part 3: config (`mixer-03-config`)

Dependencies: `serde` `=1.0.230` (derive), `toml` (newest at least seven days
old), dev `tempfile`.

### Task 3.1: Location and format

**Files:** Create `src/config.rs`; modify `src/mixer.rs` (serde on `Mode`,
lowercase), `src/main.rs` (`mod config;`), `Cargo.toml`.

**Interfaces (produces):**

```rust
pub struct Config {                       // Serialize, Deserialize, #[serde(default)]
    pub upstream: String,                 // "ws://127.0.0.1:12345"
    pub listen: SocketAddr,               // 127.0.0.1:12346
    pub priority: Vec<String>,
    pub modes: BTreeMap<String, Mode>,    // toy name -> mode
}
pub fn config_path(xdg_config_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf>;
pub fn load(path: &Path) -> Result<Config, ConfigError>;   // missing file -> Config::default()
pub fn save(path: &Path, config: &Config) -> Result<(), ConfigError>; // mkdir -p, write temp, rename
pub enum ConfigError { Read(PathBuf, io::Error), Parse(PathBuf, toml::de::Error), Write(PathBuf, io::Error) }
impl Display for ConfigError                                   // names the path
```

`config_path` uses `XDG_CONFIG_HOME` when it is set, non-empty and absolute
(the XDG rule), else `HOME/.config`, else `None`.

- [ ] **Step 1: Failing tests:** `xdg_config_home_wins`,
  `empty_or_relative_xdg_falls_back_to_home`, `no_home_gives_none`,
  `missing_file_gives_defaults` (listen `127.0.0.1:12346`, upstream
  `ws://127.0.0.1:12345`), `round_trip_keeps_modes_and_priority`,
  `save_creates_the_directory`, `bad_toml_is_an_error_and_file_is_kept`,
  `unknown_mode_name_is_an_error`, `errors_name_the_path`,
  `partial_file_fills_in_defaults`.
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat(config): read and write the config file`.

## Part 4: downstream (`mixer-04-downstream`)

Dependencies: `buttplug_server`, `buttplug_core`, `buttplug_server_device_config`,
`tokio`, `tokio-tungstenite`, `futures`, `uuid`, versions as in the spike's
`Cargo.lock`. Dev: `buttplug_client` 11.0.1 and its websocket transport (the
v4 test program), `serde_json` (the raw v3 test program).

### Task 4.1: Mirror descriptions

**Files:** Create `src/mirror.rs`.

**Interfaces (produces):**

```rust
pub struct ToyDescription { pub index: u32, pub name: String, pub features: Vec<FeatureDescription> }
pub struct FeatureDescription { pub index: u32, pub description: String,
                                pub outputs: Vec<(OutputType, RangeInclusive<i32>)> }
pub const MIRROR_PREFIX: &str = "mirror:";
pub fn build_mirror_config(toys: &[ToyDescription]) -> DeviceConfigurationManager;
pub fn upstream_index(address: &str) -> Option<u32>;      // "mirror:3" -> Some(3)
impl ToyDescription { pub fn spec(&self) -> mixer::ToySpec; }
```

Copy `build_mirror_config` and `mirror_output` from the spike; it skips
`HwPositionWithDuration` (Decision 8).

- [ ] **Step 1: Failing tests:** `mirror_keeps_names_feature_indexes_and_ranges`
  (build a device manager from the config, start scanning, read
  `device_info`), `linear_outputs_are_not_mirrored`, `upstream_index_parses_only_mirror_addresses`,
  `spec_lists_each_output_with_its_range`.
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat(mirror): describe upstream toys as mirror devices`.

### Task 4.2: One server per program

**Files:** Create `src/downstream.rs`; tests in it.

**Interfaces (produces):**

```rust
pub enum ProgramEvent {
    Connected { client: ClientId, name: String },
    Output { client: ClientId, key: OutputKey, value: i32 },
    Disconnected { client: ClientId },
}
pub type Mirrors = watch::Receiver<Arc<DeviceConfigurationManager>>;
pub async fn serve(listener: TcpListener, mirrors: Mirrors, events: mpsc::Sender<ProgramEvent>);
```

`serve` accepts forever, numbering connections from 1. Each connection takes
the current mirror config, builds its device manager and server as the spike
does (start scanning on the device manager first), and runs reader, writer,
event and observation tasks. `Connected` goes out once, after the first message
that sets `client_name()`. Observations map through `upstream_index` to an
`OutputKey`. When the socket closes: stop the event forwarding (Decision 10),
`disconnect` and `shutdown` the server, drain the observations it produces,
then send `Disconnected`.

- [ ] **Step 1: Failing tests** (bind `127.0.0.1:0`; mirrors of "Edge", two
  `Vibrate` 0..=20):
  - `v4_program_sees_mirrors_and_its_output_is_reported`: `buttplug_client`
    connects as "four", vibrates feature 1 at 50% → `Connected{name:"four"}`
    then `Output{key: (0,1,"Vibrate"), value: 10}`.
  - `v3_program_scalar_cmd_is_reported`: raw JSON, `MessageVersion: 3`,
    `ScalarCmd` 0.5 → value 10; the `DeviceList` reply has `ScalarCmd` with
    `StepCount: 20`.
  - `two_programs_are_reported_separately` (different client ids).
  - `closing_without_stop_reports_zeros_then_disconnected`.
  - `new_connections_see_the_current_mirrors` (send a new config on the watch).
  - `bad_websocket_handshake_does_not_stop_the_listener`.
  - `unparseable_message_gets_an_error_reply`.
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat(downstream): serve each program its own mirror server`.

## Part 5: upstream (`mixer-05-upstream`)

Dependencies: `buttplug_client` 11.0.1 and
`buttplug_transport_websocket_tungstenite` 12.0.0 move to normal dependencies.

### Task 5.1: Upstream client

**Files:** Create `src/upstream.rs`.

**Interfaces (produces):**

```rust
pub enum UpstreamEvent { ToysChanged, Disconnected }
pub struct Upstream;
impl Upstream {
    pub async fn connect(url: &str, scan_for: Duration) -> Result<Upstream, UpstreamError>;
    pub fn server_name(&self) -> Option<String>;
    pub fn toys(&self) -> Vec<ToyDescription>;           // by index
    pub fn events(&self) -> impl Stream<Item = UpstreamEvent> + Send + 'static;
    pub async fn send(&self, change: &Change) -> Result<(), UpstreamError>;
}
pub fn describe(device: &ButtplugClientDevice) -> ToyDescription;
pub struct UpstreamError(String);                        // Display
```

The client name is `buttplug-mixer`. `connect` starts scanning and spawns a
task that stops it after `scan_for` (Decision 7). `send` looks up device and
feature, builds `ClientDeviceOutputCommand::from_command_value(type,
Steps(value))` and calls `run_output`; a missing toy or feature is an error.

- [ ] **Step 1: Failing tests**, the fake upstream being `downstream::serve`
  with a hand-made mirror config, its `ProgramEvent::Output` standing for what
  reached the toy:
  - `reads_the_toys_with_names_features_and_ranges`.
  - `send_reaches_the_toy_in_steps` (Change 7 → `Output` value 7).
  - `send_to_a_missing_toy_is_an_error`.
  - `connect_to_nothing_is_an_error`.
  - `server_going_away_is_an_event` (abort the fake's task → `Disconnected`).
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat(upstream): connect to the real server and drive its toys`.

## Part 6: daemon (`mixer-06-daemon`)

### Task 6.1: Shared state and the mixing loop

**Files:** Create `src/daemon.rs`.

**Interfaces (produces):**

```rust
pub struct Settings { pub upstream: String, pub listen: SocketAddr,
                      pub config_path: Option<PathBuf>, pub retry: Duration, pub scan_for: Duration }
pub enum Link { Connecting, Connected(String), Down(String) }   // upstream status for the TUI
pub struct State { pub mixer: Mixer, pub config: Config, pub link: Link, pub programs: usize }
pub enum Control { SetMode(ToyIndex, Mode), MovePriority(String, i32) }
pub struct Handle { pub state: Arc<Mutex<State>>, pub control: mpsc::Sender<Control> }
pub async fn start(settings: Settings, config: Config) -> Result<(Handle, JoinHandle<()>), DaemonError>;
pub enum DaemonError { Listen(SocketAddr, io::Error) }   // Display names the address
```

`start` binds the listener (failure → `DaemonError::Listen`), spawns
`downstream::serve`, the upstream loop and the mixing loop. Upstream loop:
connect (`Link::Connecting`); on success publish mirrors and `set_toys` with
modes from the config; on `ToysChanged` do the same; on `Disconnected` or a
failed connect set `Link::Down`, `reset_levels`, publish empty mirrors, wait
`retry`, repeat. Mixing loop: one owner of the current `Upstream`; for each
`ProgramEvent` and `Control` apply it to the mixer and send the changes.
`SetMode` and `MovePriority` also update `config` and save it when
`config_path` is set; a save error is logged to stderr, not fatal.

- [ ] **Step 1: Failing tests** (fake upstream = `downstream::serve` with a
  mirror config; programs = `buttplug_client` and raw v3):
  - `two_programs_mix_through_to_the_upstream_toy` (Strongest: v4 60%, v3 30%
    → upstream sees 12 of 20; v4 stops → 6).
  - `program_disconnect_drops_its_levels`.
  - `set_mode_remixes_and_is_saved_to_the_config`.
  - `move_priority_reorders_and_is_saved`.
  - `upstream_restart_resets_levels`: stop the fake, start a new one on the
    same port, `Link::Connected` again, no level replayed.
  - `listen_address_in_use_is_reported`.
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat(daemon): wire the listener, mixer and upstream together`.

### Task 6.2: `--headless`

**Files:** Modify `src/main.rs`, `tests/cli.rs`.

`--headless` loads the config (`--config` or `config_path`), applies
`--upstream` and `--listen`, starts the daemon on a tokio runtime, prints link
changes to stderr, and exits 0 on SIGINT or SIGTERM.

- [ ] **Step 1: Failing tests:** in `main.rs`, option parsing
  (`--listen` needs a socket address, `--upstream` a value, unknown options
  rejected); in `tests/cli.rs`, `headless_runs_until_interrupted` (start with
  `--config` in a temp dir and `--listen 127.0.0.1:0`, send SIGINT with the
  `kill` command, expect exit 0) and `headless_reports_a_busy_port` (exit 1,
  stderr names the address), `headless_reports_a_broken_config`.
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat: run the mixer headless from the command line`.

## Part 7: TUI shell (`mixer-07-tui`)

Dependencies: `ratatui`, `crossterm` (with `event-stream`), dev `portable-pty`;
newest releases at least seven days old.

### Task 7.1: App state and keys

**Files:** Create `src/tui/mod.rs`, `src/tui/app.rs`, `src/tui/view.rs`.

**Interfaces (produces):**

```rust
pub struct App { pub selected: usize, pub quit: bool }
impl App { pub fn on_key(&mut self, key: KeyEvent, toys: &[ToyView]) -> Option<Control>; }
pub fn draw(frame: &mut Frame, app: &App, toys: &[ToyView], link: &Link);
pub async fn run<B: Backend>(terminal: &mut Terminal<B>, handle: Handle,
                             keys: impl Stream<Item = io::Result<Event>>) -> io::Result<()>;
```

Keys as the design sketch: `↑↓` select a toy (clamped), `←→` previous or next
of the selected toy's `modes`, sending `Control::SetMode`; `q` quits. The
screen follows the sketch: TOY, MODE (`◂ strongest ▸` on the selected row),
and a footer with the keys and the upstream link. `run` redraws on each key and
every 100 ms.

- [ ] **Step 1: Failing tests** with `TestBackend` 60×12:
  `lists_toys_with_modes_and_marks_the_selection`, `arrows_move_and_clamp`,
  `right_sends_the_next_allowed_mode`, `left_on_a_position_toy_cycles_two_modes`,
  `q_quits`, `footer_shows_keys_and_link`, `no_toys_says_waiting`.
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat(tui): add the toy list and mode selection`.

### Task 7.2: TUI from the command line

Running with no option starts the daemon and the TUI on the real terminal
(raw mode, alternate screen, restored on exit and on panic). Without a
terminal it exits 1 telling the user to use `--headless`.

- [ ] **Step 1: Failing tests** in `tests/cli.rs`:
  `tui_quits_on_q_in_a_terminal` (portable-pty, wait for "TOY", send `q`,
  expect exit 0) and `tui_without_a_terminal_suggests_headless`.
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat: run the terminal interface by default`.

## Part 8: activity (`mixer-08-activity`)

### Task 8.1: Activity history

**Files:** Create `src/tui/activity.rs`.

**Interfaces (produces):**

```rust
pub struct Activity;   // per toy: output history; per (toy, client): history
impl Activity {
    pub fn new(width: usize) -> Self;
    pub fn sample(&mut self, toys: &[ToyView]);       // one column per call
    pub fn output(&self, toy: ToyIndex) -> &[f64];
    pub fn program(&self, toy: ToyIndex, client: ClientId) -> &[f64];
}
pub fn sparkline(levels: &[f64]) -> String;           // " ▁▂▃▄▅▆▇█", 0 -> "▁"
```

Histories keep the newest `width` samples; programs that have gone are dropped.

- [ ] **Step 1: Failing tests:** `sample_appends_and_caps_at_width`,
  `gone_programs_are_dropped`, `sparkline_maps_levels_to_blocks`.
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat(tui): keep an activity history per program and toy`.

### Task 8.2: Graphs, incoming list and priority keys

The OUTPUT column shows the toy's graph; under the list, "<toy>, incoming"
lists each program with its graph and level as a percentage, as in the
sketch. `Tab` moves focus between toys and programs; with programs focused,
`↑↓` select a program and `+`/`-` raise or lower it in the priority order
(`Control::MovePriority`). The footer lists the keys for the focus.

- [ ] **Step 1: Failing tests:** `output_column_shows_the_graph`,
  `incoming_lists_programs_with_graph_and_percent`, `tab_switches_focus`,
  `plus_raises_the_selected_program`, `minus_lowers_it`.
- [ ] **Step 2–4:** fail, implement, pass.
- [ ] **Step 5:** Commit `feat(tui): show activity graphs and set the priority order`.

## Part 9: docs (`mixer-09-docs`)

### Task 9.1: README and CLAUDE.md

README: what works, how to run it (Intiface Central on 12345, programs to
12346), options, the config file with an example, network opt-in and its
warning, the decisions users will notice (1, 2, 7, 8, 9, 11), and what has not
been run against real hardware. CLAUDE.md: layout of the modules and how the
tests fake the upstream server. Both pass markdown-lint and prose-lint.

- [ ] **Step 1:** Write; `pre-commit run --all-files`.
- [ ] **Step 2:** Commit `docs: describe the finished mixer`.
