#!/usr/bin/env bash
# JS-built site coverage: visible text chars after scripts, Tangent engine vs headless Chromium.
# coverage = tangent/chrome. Host-side functional metric only (not a performance number).
# Usage: js_compare.sh [sites.txt] [outdir]   (TANGENT_ONLY=1 reuses cached Chrome numbers)
set -u
HERE=$(cd "$(dirname "$0")" && pwd); ROOT=$HERE/../..
SITES=${1:-$HERE/js_sites.txt}; OUT=${2:-/tmp/tangent-js-sweep}; mkdir -p "$OUT"
UA="Mozilla/5.0 (Linux; Android) TangentEngine/0.1 (experimental)"
(cd "$ROOT/engine" && cargo build -q --release -p tangent-engine --example load_page) || exit 1
BIN=$ROOT/engine/target/release/examples/load_page
printf "%-34s %8s %8s %6s %5s %s\n" site chrome tangent cover jserr note
grep -v '^#' "$SITES" | while read -r url; do
  [ -z "$url" ] && continue
  name=$(echo "$url" | sed -E 's#https?://##; s#/$##; s#[/?]#_#g')
  if [ "${TANGENT_ONLY:-0}" != 1 ] || [ ! -s "$OUT/$name.chrome" ]; then
    (cd /tmp && timeout 90 node "$HERE/chrome_ref.js" "$url") > "$OUT/$name.chrome" 2>&1
  fi
  c=$(grep -oE '^[0-9]+' "$OUT/$name.chrome" || echo 0)
  meta=$(curl -sS -L --compressed --max-redirs 10 --max-time 30 -A "$UA" -o "$OUT/$name.html" -w "%{http_code} %{url_effective}" "$url" 2>/dev/null) || meta="000 $url"
  final=${meta#* }
  TANGENT_NET=1 TANGENT_SETTLE_MS=${SETTLE:-6000} timeout 180 "$BIN" "$OUT/$name.html" "$final" > /dev/null 2> "$OUT/$name.log"; rc=$?
  t=$(grep -oP '^content: \K[0-9]+' "$OUT/$name.log" || echo 0)
  e=$(grep -c '^console error' "$OUT/$name.log")
  cov=$(awk -v t="$t" -v c="$c" 'BEGIN{ if (c>0) printf "%d%%", 100*t/c; else print "-" }')
  note="http ${meta%% *}"; [ $rc -ne 0 ] && note="$note CRASH($rc)"
  printf "%-34s %8s %8s %6s %5s %s\n" "$name" "$c" "$t" "$cov" "$e" "$note"
done
