#!/usr/bin/env bash
# Fail if a built Android library references a symbol that Android's system libraries (at the
# engine's minimum API level) do not provide. Such a library builds and links fine but dies in
# System.loadLibrary on the device ("cannot locate symbol …") — exactly how a missing
# compiler-rt builtin (__clear_cache, arm64 only) reached a phone. Weak references are allowed.
#
#   check-android-symbols.sh <ndk dir> <api level> <lib.so>...
set -euo pipefail
NDK="$1"; API="$2"; shift 2
B="$NDK/toolchains/llvm/prebuilt/linux-x86_64"
status=0
for so in "$@"; do
  case "$so" in
    */arm64-v8a/*) triple=aarch64-linux-android ;;
    */x86_64/*) triple=x86_64-linux-android ;;
    *) echo "skip $so (unknown ABI)"; continue ;;
  esac
  S="$B/sysroot/usr/lib/$triple/$API"
  # __tls_get_addr (x86 TLS) is exported by the dynamic linker itself, not by a sysroot stub.
  provided=$({ for l in libc libm libdl liblog libandroid; do "$B/bin/llvm-nm" -D --defined-only "$S/$l.so"; done; echo "T __tls_get_addr"; } | awk '{print $NF}' | sed 's/@.*//' | sort -u)
  # Strong undefined symbols only ("U"); weak ones ("w"/"v") may legitimately stay unresolved.
  missing=$(comm -23 <("$B/bin/llvm-nm" -D --undefined-only "$so" | awk '$1=="U"{print $2}' | sed 's/@.*//' | sort -u) <(echo "$provided"))
  if [ -n "$missing" ]; then
    echo "ERROR: $so needs symbols Android API $API does not provide:"; echo "$missing" | sed 's/^/  /'
    status=1
  fi
done
exit $status
