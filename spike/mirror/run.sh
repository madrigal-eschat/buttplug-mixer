#!/bin/sh
# Runs the whole throwaway test. Needs intiface-engine on PATH or in $ENGINE.
# Ports: engine 22345, engine device manager 22817, mixer 22346 (kept off Intiface Central's 12345).
set -u
ENGINE=${ENGINE:-intiface-engine}
OUT=${OUT:-./out}
mkdir -p "$OUT"
cargo build -q || exit 1
BIN=./target/debug
cat > "$OUT/upstream-user-config.json" <<'JSON'
{"version":{"major":5,"minor":57},"user_configs":{"protocols":{"aneros":{"communication":[{"websocket":{"name":"spike-aneros"}}]}}}}
JSON
wait_port() { i=0; until nc -z 127.0.0.1 "$1" 2>/dev/null; do i=$((i+1)); [ $i -gt 40 ] && return 1; sleep 0.25; done; }

"$ENGINE" --websocket-port 22345 --use-device-websocket-server --device-websocket-server-port 22817 \
  --user-device-config-file "$OUT/upstream-user-config.json" --server-name upstream-engine --log info \
  > "$OUT/engine.log" 2>&1 &
ENGINE_PID=$!
sleep 1
$BIN/fakedevice ws://127.0.0.1:22817 > "$OUT/device.log" 2>&1 &
DEVICE_PID=$!
wait_port 22345
sleep 1
$BIN/mixer ws://127.0.0.1:22345 22346 > "$OUT/mixer.log" 2>&1 &
MIXER_PID=$!
wait_port 22346
# v4 holds 60% for 4s; v3 joins 1s later at 30% and holds 4s: both are connected at once.
$BIN/v4client ws://127.0.0.1:22346 0.6 4 > "$OUT/v4.log" 2>&1 &
V4_PID=$!
sleep 1
$BIN/v3client ws://127.0.0.1:22346 0.3 4 > "$OUT/v3.log" 2>&1
wait $V4_PID
sleep 1
kill $MIXER_PID $DEVICE_PID $ENGINE_PID 2>/dev/null
for f in device mixer v4 v3; do echo "===== $f"; cat "$OUT/$f.log"; done
