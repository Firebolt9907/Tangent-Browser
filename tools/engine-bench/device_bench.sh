#!/usr/bin/env bash
# Engine benchmark on a physical Android device (BENCHMARKS.md → "Device protocol").
#
#   tools/engine-bench/device_bench.sh [iterations]
#
# 1. Cross-compiles the engine micro-benchmark for arm64 and runs it on the device against the
#    same fixtures as the host run (CPU-only; no app, no UI, no GeckoView).
# 2. Records a Perfetto trace with CPU frequency/idle, scheduling and — where the device exposes
#    ODPM rails (Pixel 6+) — per-rail energy, so energy per workload can be computed.
#
# Controls the harness enforces or records (do not compare runs that differ in these):
#   screen brightness pinned, battery temperature logged before/after, charging disabled where the
#   device allows (dumpsys battery unplug), 60 s idle settle, airplane mode recommended.
#
# STATUS: written but not yet executed on a device (no device was attached in the authoring
# environment). Treat its first run as part of validating the harness itself.
set -euo pipefail
ITERS="${1:-20}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$ROOT/tools/engine-bench/results/$(date +%Y%m%d-%H%M%S)"
mkdir -p "$OUT"
DEV=/data/local/tmp/tangent-bench

adb get-state >/dev/null
adb shell getprop ro.product.model > "$OUT/device.txt"
adb shell getprop ro.build.fingerprint >> "$OUT/device.txt"

( cd "$ROOT/engine" && cargo ndk -t arm64-v8a -P 26 build --release -p tangent-engine --example bench )
adb shell mkdir -p "$DEV/fixtures"
adb push "$ROOT/engine/target/aarch64-linux-android/release/examples/bench" "$DEV/bench" >/dev/null
adb push "$ROOT"/engine/fixtures/*.html "$DEV/fixtures/" >/dev/null

# Controls.
adb shell settings put system screen_brightness_mode 0
adb shell settings put system screen_brightness 100
adb shell dumpsys battery unplug || true
adb shell dumpsys battery | grep -E "temperature|level" > "$OUT/battery_before.txt"
sleep 60

# Perfetto: CPU + scheduling + power rails (rails silently absent on devices without ODPM).
cat > "$OUT/perfetto.cfg" <<'CFG'
buffers { size_kb: 65536 fill_policy: RING_BUFFER }
data_sources { config { name: "linux.ftrace" ftrace_config {
  ftrace_events: "sched/sched_switch" ftrace_events: "power/cpu_frequency" ftrace_events: "power/cpu_idle"
  ftrace_events: "sched/sched_wakeup" } } }
data_sources { config { name: "android.power" android_power_config {
  battery_poll_ms: 250 collect_power_rails: true
  battery_counters: BATTERY_COUNTER_CHARGE battery_counters: BATTERY_COUNTER_CURRENT } } }
duration_ms: 120000
CFG
adb push "$OUT/perfetto.cfg" /data/local/tmp/tangent.cfg >/dev/null
adb shell "perfetto --txt -c /data/local/tmp/tangent.cfg -o /data/misc/perfetto-traces/tangent.pftrace --background"
sleep 2
adb shell "cd $DEV && ./bench $ITERS fixtures/*.html" | tee "$OUT/bench.jsonl"
adb shell "pkill -INT perfetto" || true
sleep 3
adb pull /data/misc/perfetto-traces/tangent.pftrace "$OUT/" >/dev/null || echo "trace pull failed"
adb shell dumpsys battery | grep -E "temperature|level" > "$OUT/battery_after.txt"
adb shell dumpsys battery reset || true
echo "Results in $OUT (open the .pftrace in ui.perfetto.dev; rails under 'Power')."
