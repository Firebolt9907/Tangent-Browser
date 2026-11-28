#!/usr/bin/env bash
# Functional (NOT performance) checks of the Tangent engine on an Android emulator or device.
#
#   tools/emulator/functional_test.sh [serial]
#
# Requires the app (com.firebolt9907.tangentbrowser.engine, built with -PtangentAbis=<device abi>)
# to be installed. Sets the engine choice to Tangent, launches, then drives real input through
# Android's input pipeline: link tap -> navigation, back, fling scroll, refused network link,
# "Switch to Gecko". Coordinates assume a 1080x2400 / 420dpi screen (pixel_6 AVD).
# Software-emulated (no KVM) runs are slow: generous sleeps are intentional.
set -uo pipefail
A="adb ${1:+-s $1}"
P=com.firebolt9907.tangentbrowser.engine
OUT="${OUT:-$(mktemp -d)}"
fail=0
ok()   { echo "PASS - $*"; }
bad()  { echo "FAIL - $*"; fail=1; }
title() { $A shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1
          $A shell cat /sdcard/ui.xml | grep -oE 'text="[^"]*" resource-id="" class="android.widget.TextView"[^>]*bounds="\[0,0\]' | head -1 | sed -E 's/text="([^"]*)".*/\1/'; }
top()  { $A shell dumpsys activity activities | grep -m1 topResumedActivity | grep -oE '[A-Za-z]+Activity' | tail -1; }
shot() { $A exec-out screencap -p > "$OUT/$1.png"; }

$A shell setprop debug.hwui.drawing_enabled 1 >/dev/null 2>&1 || true  # ATD images disable app drawing
# Keep the display on for the whole run: a sleeping display makes screencap black and drops input.
$A shell svc power stayon true; $A shell settings put system screen_off_timeout 1800000
$A shell input keyevent KEYCODE_WAKEUP
$A shell "run-as $P sh -c 'mkdir -p shared_prefs && echo \"<?xml version=\\\"1.0\\\" encoding=\\\"utf-8\\\" standalone=\\\"yes\\\" ?><map><string name=\\\"engineBackend\\\">TANGENT</string></map>\" > shared_prefs/tangent_global_prefs.xml'"
# MainActivity asks for notifications at launch; pre-grant so the Gecko check sees the browser.
$A shell pm grant $P android.permission.POST_NOTIFICATIONS 2>/dev/null || true
$A shell am force-stop $P
$A logcat -c
$A shell am start -n $P/com.firebolt9907.tangentbrowser.MainActivity >/dev/null
sleep "${BOOT_WAIT:-75}"

[ "$(top)" = "EnginePreviewActivity" ] && ok "Tangent choice redirects MainActivity to the engine browser" || bad "top activity is $(top)"
[ "$(title)" = "Tangent engine proof of concept" ] && ok "page <title> reaches the Kotlin title bar" || bad "title='$(title)'"
shot 01-start

# Tap "a link" in the Text card -> second.html (layout: title bar, banner, address field, page)
$A shell input tap 530 852; sleep 20
[ "$(title)" = "Second page" ] && ok "link tap navigates (hit test + base URL + history)" || bad "after tap title='$(title)'"
shot 02-second

# The network link on the second page must be refused (stay on the page, no blank document).
$A shell input tap 280 859; sleep 15   # the "A network URL" link (https://example.com/)
[ "$(title)" = "Second page" ] && ok "network link does not replace the document" || bad "after network tap title='$(title)'"

$A shell input keyevent KEYCODE_BACK; sleep 20
[ "$(title)" = "Tangent engine proof of concept" ] && ok "back returns to the first page" || bad "after back title='$(title)'"

shot 03-before-scroll
$A shell input swipe 540 1900 540 700 150; sleep 20
shot 04-after-scroll
python3 - "$OUT" <<'PY' && ok "fling scroll moves the content" || bad "scroll did not change the page"
import sys
from PIL import Image, ImageChops
d = sys.argv[1]
a = Image.open(f"{d}/03-before-scroll.png").convert("RGB").crop((0, 300, 1080, 2400))
b = Image.open(f"{d}/04-after-scroll.png").convert("RGB").crop((0, 300, 1080, 2400))
sys.exit(0 if ImageChops.difference(a, b).getbbox() else 1)
PY

if $A logcat -d | grep -qE "FATAL EXCEPTION|SIGSEGV|SIGABRT.*$P|UnsatisfiedLinkError"; then bad "crash in logcat"; else ok "no crashes in logcat"; fi

# Switch to Gecko: tap the button, expect MainActivity (Gecko) on top and the pref flipped.
$A shell input tap 900 50; sleep 60
pref=$($A shell "run-as $P cat shared_prefs/tangent_global_prefs.xml" | grep -o 'engineBackend">[A-Z]*' | cut -d'>' -f2)
[ "$pref" = "GECKO" ] && ok "Switch to Gecko stores GECKO" || bad "engineBackend=$pref"
[ "$(top)" = "MainActivity" ] && ok "Gecko browser is on top after switching" || bad "top after switch is $(top)"
shot 05-gecko

echo "screenshots: $OUT"
exit $fail
