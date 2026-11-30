#!/usr/bin/env bash
# Load one URL in the running engine browser on the emulator, then report the load-progress line,
# the title and a screenshot. Usage: load_url.sh <url> [wait-seconds] [shot-dir]
# Functional check only (software emulation: timings are not meaningful, BENCHMARKS.md).
set -u
A=${ADB:-/opt/android-sdk/platform-tools/adb}; P=com.firebolt9907.tangentbrowser.engine
URL=$1; WAIT=${2:-60}; OUT=${3:-/tmp/tangent-shots}; mkdir -p "$OUT"
# Delete first: a failed dump (busy UI) would otherwise re-read the previous site's file.
dump() { $A shell rm -f /sdcard/ui.xml; $A shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1; $A shell cat /sdcard/ui.xml 2>/dev/null; }
# Open by intent: MainActivity forwards http(s) data to the engine browser when Tangent is chosen.
# (Typing into the address bar is unreliable under software emulation: taps can be dropped and
# leave focus on "Switch to Gecko".)
$A shell am force-stop $P
$A shell am start -n $P/com.firebolt9907.tangentbrowser.MainActivity -a android.intent.action.VIEW -d "'$URL'" >/dev/null
t0=$(date +%s); last=""; prog=""
while [ $(( $(date +%s) - t0 )) -lt "$WAIT" ]; do
  sleep 5
  xml=$(dump)
  prog=$(echo "$xml" | grep -oE 'text="[0-9]+%[^"]*"' | head -1)
  [ "$prog" != "$last" ] && { echo "  t=$(( $(date +%s) - t0 ))s $prog"; last=$prog; }
  echo "$prog" | grep -qE 'Done|Failed' && break
done
title=$(echo "$xml" | grep -oE 'text="[^"]*"' | head -1)
name=$(echo "$URL" | sed -E 's#https?://##; s#[/?].*##')
$A exec-out screencap -p > "$OUT/$name.png"
crashed=$($A shell "run-as $P ls cache/shared 2>/dev/null" | grep -c crash)
echo "RESULT $URL title=$title progress=$prog crash_files=$crashed shot=$OUT/$name.png"
