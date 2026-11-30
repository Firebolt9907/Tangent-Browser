#!/usr/bin/env bash
# Boot a headless Android emulator for FUNCTIONAL tests and install the engine build.
#
#   tools/emulator/setup.sh
#
# Works without hardware virtualisation (no /dev/kvm, e.g. cloud containers) by forcing
# software CPU emulation (TCG). That is ~10-50x slower than a phone: boot takes ~6 min,
# install ~4 min, and timings from it are meaningless — never use it for performance claims
# (BENCHMARKS.md). With KVM available it simply runs much faster.
set -euo pipefail
export ANDROID_HOME="${ANDROID_HOME:-/opt/android-sdk}" ANDROID_SDK_ROOT="${ANDROID_HOME}"
SDK="$ANDROID_HOME"; A="$SDK/platform-tools/adb"
IMG="system-images;android-35;aosp_atd;x86_64"   # ATD: Google's slim headless test image
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"

# `yes` dies of SIGPIPE once sdkmanager exits; under pipefail that would abort the script.
(yes || true) | "$SDK/cmdline-tools/latest/bin/sdkmanager" emulator platform-tools "$IMG" >/dev/null
if [ ! -d ~/.android/avd/tangent_atd.avd ]; then
  echo no | "$SDK/cmdline-tools/latest/bin/avdmanager" create avd -n tangent_atd -k "$IMG" -d pixel_6 --force
  printf 'hw.ramSize=4096\ndisk.dataPartition.size=6G\nhw.cpu.ncore=4\n' >> ~/.android/avd/tangent_atd.avd/config.ini
fi

if ! "$A" devices | grep -q emulator-; then
  accel=()
  if [ ! -e /dev/kvm ]; then export ANDROID_I_WANT_MY_TCG=yes; accel=(-accel off); fi
  nohup "$SDK/emulator/emulator" -avd tangent_atd "${accel[@]}" -no-window -no-audio -no-boot-anim \
    -no-snapshot -gpu swiftshader_indirect -camera-back none -camera-front none > /tmp/tangent-emulator.log 2>&1 &
fi
"$A" wait-for-device
until [ "$("$A" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ]; do sleep 10; done
"$A" shell setprop debug.hwui.drawing_enabled 1   # ATD disables app drawing by default

( cd "$ROOT" && ./gradlew :app:assembleDebug -PtangentAbis=x86_64 )
"$A" install -r -t "$ROOT/app/build/outputs/apk/debug/app-debug.apk"
# AOT-compile: interpreted first launch under TCG exceeds Android's process-start ANR limit.
"$A" shell cmd package compile -m speed -f com.firebolt9907.tangentbrowser.engine
echo "Ready. Run tools/emulator/functional_test.sh"
