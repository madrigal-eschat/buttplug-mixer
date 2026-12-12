# Throwaway test: mirrored devices on buttplug_server

Answer: **yes.** A server built on `buttplug_server` 12.0.2 mirrors the devices of
a real engine, takes a v3 client and a v4 client at the same time, and every
command reaches the real server and its device. Recommendation: **go ahead with
approach A.**

## Set-up

- Upstream: `intiface-engine` 5.0.5 (`cargo install`, published 2026-10-04) on
  port 22345, with `--use-device-websocket-server`. Its CLI has no switch for the
  library's simulated devices, so the test device is `fakedevice`: it registers
  with the engine's websocket device manager as an Aneros Vivi (two vibrators,
  0–127) and prints each byte packet the engine writes to it.
- `mixer` (this crate): an ordinary `buttplug_client` 11.0.1 client of the
  engine, and a Buttplug server on port 22346.
- `v4client`: `buttplug_client` 10.0.3, the major version
  dev-events-haptics-bridge uses.
- `v3client`: raw websocket, spec v3 JSON (`RequestServerInfo` with
  `MessageVersion: 3`, `ScalarCmd`, `StopDeviceCmd`).
- `run.sh` runs the lot; the ports stay clear of Intiface Central's 12345.
  Logs of one run are in `sample-output/`. Its `conn 1` is the script's port
  probe, not a client.

## Result (one run, trimmed)

    v4 connects, vibrates both motors at 0.6     -> device: F1 4D, F2 4D  (77/127)
    v3 connects while v4 is still holding, 0.3   -> device: F1 27, F2 27  (39/127)
    v4 StopCmd, then v3 StopDeviceCmd            -> device: F1 00, F2 00

The mixer log shows both connections open at once: conn 2 at `spec Version4`
and conn 3 at `spec Version3`, each with the mirrored "Aneros Vivi" in its own
spec's `DeviceList` shape (v3 gets `ScalarCmd` with `StepCount: 127`).

## How it works, with the APIs

1. **Read the real devices.** `ButtplugClient::connect`, `start_scanning`,
   `devices()`; each `ClientDeviceFeature::feature()` gives a `DeviceFeature`
   with its output types and step ranges.
2. **Describe mirror devices.** The server library already has a "simulated"
   protocol and comm manager. For each upstream device, on the
   `DeviceConfigurationManagerBuilder` from `load_protocol_configs(&None, &None,
   false)`:
   - `communication_specifier("simulated", Simulated(SimulatedSpecifier::new(id)))`
   - `base_device_definition(BaseDeviceIdentifier::new_with_identifier("simulated", id), ...)`,
     built from `ServerDeviceDefinitionBuilder` and `ServerDeviceFeature::new`,
     which copy the upstream feature indexes and step ranges
   - `add_simulated_devices(SimulatedDeviceConfigEntry { address: "mirror:<upstream index>", .. })`
3. **One server per connection.** The websocket server transport accepts only
   one client, so the mixer runs its own `TcpListener` and
   `tokio_tungstenite::accept_async`. Each connection gets:
   - `ServerDeviceManagerBuilder::new_with_arc(dcm).add_simulated_devices_if_configured().emit_output_observations(true)`
   - `ButtplugServerBuilder::new(dm).finish()`
   - its own `ButtplugServerJSONSerializer`, then `server.parse_message` for
     each incoming message and `server.event_stream()` for events.

   A `StartScanning` sent straight to the device manager
   (`dm.parse_message(ButtplugCheckedClientMessageV4::StartScanning(..))`)
   makes the mirrors exist before the client asks, so clients that only call
   `RequestDeviceList` see them too.
4. **Commands to the real server.** `server.output_observation_stream()`
   yields an `OutputObservation { device_index, feature_index, output_type,
   value }` (value in device steps) for every output the server's device layer
   runs, after the library has converted the message to v4. Because each
   connection has its own device manager, the stream already says which client
   sent it. The mixer maps the device through `dm.device_info(i).identifier().address()`
   back to the upstream index and sends
   `ClientDeviceFeature::run_output(ClientDeviceOutputCommand::from_command_value(type, Steps(v)))`.
   This is where the mixing modes go. Stop and disconnect come through the same
   stream as zeros.

## Protocol versions

The library does the downgrade for us. `ButtplugServerJSONSerializer` picks the
spec from the first `RequestServerInfo` (`MessageVersion` or
`ProtocolVersionMajor`). `ButtplugServer::parse_message` turns v0–v3 messages
into checked v4 messages; v3 `ScalarCmd` 0.3 became `Vibrate` 39 of 127. Replies
and events go back out in the client's spec. We write no version translation.

## What does not work, or needs care

- **One shared device manager is the wrong shape.**
  `ButtplugServerBuilder::with_shared_device_manager` exists, and the engine
  uses it, but the observation stream has no client tag. The device also drops a
  command equal to the previous one, so client B setting the level client A
  already set would be invisible. One device manager per connection avoids both.
- **Mirrors are fixed at start.** The mirror config is built once, from the
  devices the upstream has when the mixer connects. Toys that appear later need
  a rebuild of the config and the per-connection managers, or a reconnect of
  clients. This is for the real design to solve; the APIs exist
  (`DeviceConfigurationManager::add_simulated_device`, `remove_simulated_device`)
  but base definitions can only be added on the builder.
- **Teardown event bug.** After `server.shutdown()` the library emits a v4
  `DeviceList` that it cannot convert for a v3 client and logs
  `MessageConversionError ... This is a server bug.` The client is already
  gone, so nothing breaks; the real mixer should stop forwarding events once
  the socket closes.
- **Not covered here:** `HwPositionWithDuration` outputs, sensors (input
  commands), and ping timeouts. The mirror passes no sensors through.
- The spike forwards the latest command only: no mixing. v3's stop sent zeros
  upstream even though v4 had already stopped.

## Recommendation

Go ahead with approach A. The library supplies protocol negotiation, v3/v4
conversion, per-client state, and a typed per-client stream of output commands
in device steps, which is the input the mixing modes need. What we write is the
mirror description, the accept loop, and the forwarding. Approach B would mean
writing the version conversion ourselves, which this test shows we do not need.

## Dependency ages

Every crate in `Cargo.lock` is at least seven days old except `serde`,
`serde_core` and `serde_derive` 1.0.230 (2026-12-08): the buttplug crates
require `^1.0.229`, 1.0.229 is yanked, so 1.0.230 is the only choice.

## Decisions taken

- Test device: the engine's websocket device manager with an Aneros-protocol
  fake, because the engine CLI cannot turn on simulated devices.
- Mirrors use the library's "simulated" protocol, not a custom comm manager or
  protocol handler; it needed no code inside the library.
- One device manager per client connection, for client-tagged observations.
- Ports 22345, 22346 and 22817, so the test never touches a running Intiface
  Central.
