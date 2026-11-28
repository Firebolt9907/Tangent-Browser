#!/usr/bin/env bash
# Real-site sweep (host): fetch each site's HTML the way TangentFetcher does (same UA/Accept, no
# cookies), then load it in the engine with examples/load_page and record per-stage timings,
# script errors and crashes. Host timings are for finding failures and relative regressions only —
# not performance claims (BENCHMARKS.md). Usage: sweep.sh [sites.txt] [outdir]
set -u
HERE=$(cd "$(dirname "$0")" && pwd); ROOT=$HERE/../..
SITES=${1:-$HERE/sites.txt}; OUT=${2:-/tmp/tangent-sweep}; mkdir -p "$OUT"
UA="Mozilla/5.0 (Linux; Android) TangentEngine/0.1 (experimental)"
ACCEPT="text/html,application/xhtml+xml,image/avif,image/webp,image/png,image/*,text/css,*/*;q=0.8"
(cd "$ROOT/engine" && cargo build -q --release -p tangent-engine --example load_page) || exit 1
BIN=$ROOT/engine/target/release/examples/load_page
printf "%-28s %5s %8s %8s %8s %6s %5s %s\n" site http html_kb create_ms frame_ms reqs jserr result
grep -v '^#' "$SITES" | while read -r url; do
  [ -z "$url" ] && continue
  name=$(echo "$url" | sed -E 's#https?://##; s#/.*##')
  meta=$(curl -sS -L --max-redirs 10 --max-time 30 -A "$UA" -H "Accept: $ACCEPT" -o "$OUT/$name.html" \
    -w "%{http_code} %{url_effective}" "$url" 2>/dev/null) || meta="000 $url"
  code=${meta%% *}; final=${meta#* }
  kb=$(( $(stat -c %s "$OUT/$name.html" 2>/dev/null || echo 0) / 1024 ))
  if [ ! -s "$OUT/$name.html" ]; then printf "%-28s %5s %8s %8s %8s %6s %5s %s\n" "$name" "$code" 0 - - - 0 NO_HTML; continue; fi
  timeout 120 "$BIN" "$OUT/$name.html" "$final" > /dev/null 2> "$OUT/$name.log"; rc=$?
  c=$(grep -oP 'create.*: \K[0-9]+' "$OUT/$name.log"); f=$(grep -oP '^first frame: \K[0-9]+' "$OUT/$name.log")
  r=$(grep -oP '^resource requests: \K[0-9]+' "$OUT/$name.log"); e=$(grep -c '^console error' "$OUT/$name.log")
  case $rc in 0) res=ok;; 124) res=TIMEOUT;; *) res="CRASH($rc)";; esac
  printf "%-28s %5s %8s %8s %8s %6s %5s %s\n" "$name" "$code" "$kb" "${c:--}" "${f:--}" "${r:--}" "$e" "$res"
done
