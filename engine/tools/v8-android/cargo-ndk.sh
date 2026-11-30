#!/usr/bin/env bash
# `cargo ndk` with V8 (rusty_v8 / the `v8` crate) built from source for Android.
#
# rusty_v8 publishes no Android prebuilts, and its from-source Android path is untested upstream
# (152.x): the bundled Chromium build files need three local fixes, applied idempotently to the
# crate's unpacked source in ~/.cargo/registry. Host builds are unaffected (they use prebuilts).
#
#   engine/tools/v8-android/cargo-ndk.sh <cargo ndk args…>
#   e.g. cargo-ndk.sh -t arm64-v8a -P 26 build --release -p tangent-engine-android
#
# The first build per ABI compiles V8 (hours on a small machine) into ~/.cache/tangent-v8/archives;
# later builds just link it. TANGENT_V8_ARCHIVE_DIR points elsewhere (e.g. a shared cache).
#
# Needs network access to chromium.googlesource.com, commondatastorage.googleapis.com,
# chrome-infra-packages.appspot.com and dl.google.com (NDK r26c).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ENGINE="$HERE/../.."
VER=$(grep -A1 'name = "v8"' "$ENGINE/Cargo.lock" | grep -oE '[0-9]+\.[0-9]+\.[0-9]+')
SRC=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/v8-"$VER" | head -1)
[ -d "$SRC" ] || (cd "$ENGINE" && cargo fetch && SRC=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/v8-"$VER" | head -1))
echo "v8 $VER source: $SRC"

# 1. GN binary: the crate's downloader ignores HTTPS proxies, so fetch it with curl.
TOOLS="${V8_TOOLS_DIR:-$HOME/.cache/tangent-v8-tools}"
if [ ! -x "$TOOLS/gn/gn" ]; then
  GV=$(grep -h "'gn_version'" "$SRC/v8/DEPS" | grep -oE "git_revision:[0-9a-f]+")
  CIPD=https://chrome-infra-packages.appspot.com/_ah/api/repo/v1
  IID=$(curl -s "$CIPD/instance/resolve?package_name=gn/gn/linux-amd64&version=$GV" | sed 1d | python3 -c 'import sys,json;print(json.load(sys.stdin)["instance_id"])')
  URL=$(curl -s "$CIPD/instance?package_name=gn/gn/linux-amd64&instance_id=$IID" | sed 1d | python3 -c 'import sys,json;print(json.load(sys.stdin)["fetch_url"])')
  mkdir -p "$TOOLS" && curl -sL "$URL" -o "$TOOLS/gn.zip" && unzip -o -q "$TOOLS/gn.zip" -d "$TOOLS/gn"
fi

# 2. Chromium's android config expects the NDK under android_toolchain/ and a version variable
#    that this snapshot no longer defines.
python3 - "$SRC/build/config/android/config.gni" <<'PY'
import sys
p = sys.argv[1]; s = open(p).read()
a = '  android_ndk_root = "//third_party/android_toolchain/ndk"\n'
if a in s:
    s = s.replace(a, '  # tangent: rusty_v8 unpacks NDK r26c here\n  android_ndk_root = "//third_party/android_ndk"\n'
                     '  android_ndk_version = "r26c"\n  android_ndk_major_version = 26\n')
    open(p, 'w').write(s)
PY

# 3. The crate omits Android test-runner .pydeps files that GN reads (targets we never build).
for f in pylib/results/presentation/test_results_presentation devil_chromium apk_operations \
         test_runner test_wrapper/logdog_wrapper resource_sizes; do
  mkdir -p "$(dirname "$SRC/build/android/$f.pydeps")"; touch "$SRC/build/android/$f.pydeps"
done

# 4. ICU data: the crate ships none (upstream CI uses a full checkout). Fetch the pinned revision.
ICU_REV=$(grep -A1 "'third_party/icu':" "$SRC/v8/DEPS" | grep -oE "'[0-9a-f]{40}'" | tr -d "'")
for f in android/icudtl.dat common/icudtl.dat; do
  if [ ! -s "$SRC/third_party/icu/$f" ]; then
    mkdir -p "$(dirname "$SRC/third_party/icu/$f")"
    curl -sf "https://chromium.googlesource.com/chromium/deps/icu/+/$ICU_REV/$f?format=TEXT" | base64 -d > "$SRC/third_party/icu/$f"
  fi
done

# 5. Host-tool sysroot.
[ -d "$SRC/build/linux/debian_bullseye_amd64-sysroot" ] || python3 "$SRC/build/linux/sysroot_scripts/install-sysroot.py" --arch=amd64

NDK="${ANDROID_NDK_HOME:-$(ls -d "${ANDROID_HOME:-/opt/android-sdk}"/ndk/* | sort | tail -1)}"
cd "$ENGINE"
# Temporal is built from Chromium's vendored Rust ICU4X crates, which the published crate omits
# (third_party/rust/chromium_crates_io). Until they are vendored here, Android builds ship without
# the Temporal API (listed in COMPATIBILITY.md). Everything else in V8 is unaffected.
export GN_ARGS="${GN_ARGS:-} v8_enable_temporal_support=false"
# V8 is built from source once per ABI and cached as a rusty_v8 "archive directory" (static lib +
# generated binding named like upstream release assets). The real build then links against it.
#
# Bindings: rusty_v8 regenerates them with bindgen, which needs libclang >= 21.1 matching Chromium's
# libc++ — neither the NDK's (21.0) nor Ubuntu's (20) qualify, and Chromium ships no Linux libclang.
# The published bindings for the same CPU on Linux are generated from the same headers, bundled
# libc++ and LP64 ABI, so they are reused for Android (verified by the emulator functional tests).
ARCHIVES="${TANGENT_V8_ARCHIVE_DIR:-$HOME/.cache/tangent-v8/archives}"
mkdir -p "$ARCHIVES"
abis=()
prev=""
for a in "$@"; do
  [ "$prev" = "-t" ] && abis+=("$a")
  prev="$a"
done
for abi in "${abis[@]}"; do
  case "$abi" in
    arm64-v8a) target=aarch64-linux-android; linux=aarch64-unknown-linux-gnu ;;
    x86_64) target=x86_64-linux-android; linux=x86_64-unknown-linux-gnu ;;
    *) echo "unsupported ABI for V8: $abi" >&2; exit 1 ;;
  esac
  lib="$ARCHIVES/librusty_v8_release_$target.a"
  bind="$ARCHIVES/src_binding_release_$target.rs"
  if [ ! -s "$lib" ]; then
    echo "[v8] building V8 from source for $abi (hours on a small machine)..." >&2
    env ANDROID_NDK_HOME="$NDK" V8_FROM_SOURCE=1 GN="$TOOLS/gn/gn" NINJA="$(command -v ninja)" \
      cargo ndk -t "$abi" -P 26 build --release -p v8 >&2 || true   # bindgen step is expected to fail
    built="$ENGINE/target/$target/release/gn_out/obj/librusty_v8.a"
    [ -s "$built" ] || { echo "[v8] V8 build for $abi produced no archive" >&2; exit 1; }
    cp "$built" "$lib"
  fi
  if [ ! -s "$bind" ]; then
    curl -sfL -o "$bind" "https://github.com/denoland/rusty_v8/releases/download/v$VER/src_binding_release_$linux.rs"
  fi
done
exec env ANDROID_NDK_HOME="$NDK" RUSTY_V8_ARCHIVE="$ARCHIVES" cargo ndk "$@"
