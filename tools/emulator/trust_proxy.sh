#!/usr/bin/env bash
# TEST EMULATOR ONLY (userdebug image, adb root). Route the emulator's HTTP(S) through the
# container's agent proxy and add that proxy's CA to the *system* trust store for this boot, so
# real-site functional tests work in an egress-proxied container. Nothing changes in the app:
# its fetcher keeps trusting only system CAs. Must be re-run after every emulator boot.
#   trust_proxy.sh [proxy-port] [ca.pem]
set -euo pipefail
A=${ADB:-/opt/android-sdk/platform-tools/adb}
PORT=${1:-$(echo "${HTTPS_PROXY:-http://127.0.0.1:44745}" | sed -E 's#.*:([0-9]+)/?$#\1#')}
CA=${2:-/root/.ccr/agent-proxy-ca.crt}
hash=$(openssl x509 -inform PEM -subject_hash_old -in "$CA" -noout)
$A root >/dev/null; sleep 3; $A wait-for-device
$A push "$CA" /data/local/tmp/$hash.0 >/dev/null
$A shell sh -s <<SH
set -e
mkdir -p /data/local/tmp/cacerts
cp /apex/com.android.conscrypt/cacerts/* /data/local/tmp/cacerts/ 2>/dev/null || cp /system/etc/security/cacerts/* /data/local/tmp/cacerts/
cp /data/local/tmp/$hash.0 /data/local/tmp/cacerts/
mount -t tmpfs tmpfs /system/etc/security/cacerts
cp /data/local/tmp/cacerts/* /system/etc/security/cacerts/
chown root:root /system/etc/security/cacerts/*; chmod 644 /system/etc/security/cacerts/*
chcon u:object_r:system_file:s0 /system/etc/security/cacerts /system/etc/security/cacerts/*
# Android 14+: Conscrypt reads its APEX copy, per mount namespace (zygotes and running apps).
for pid in \$(pidof zygote zygote64) \$(ps -A -o PID,PPID | awk 'NR>1{print \$1}'); do
  [ -e /proc/\$pid/ns/mnt ] || continue
  nsenter --mount=/proc/\$pid/ns/mnt -- mount --bind /system/etc/security/cacerts /apex/com.android.conscrypt/cacerts 2>/dev/null || true
done
SH
# ATD boots with no connected network: join the emulator's virtual Wi-Fi.
$A shell "svc wifi enable; cmd wifi start-scan" >/dev/null
timeout 90 bash -c "until $A shell cmd wifi list-scan-results | grep -q AndroidWifi; do sleep 5; done"
$A shell cmd wifi connect-network AndroidWifi open >/dev/null
timeout 120 bash -c "until $A shell ip route | grep -q wlan0; do sleep 5; done"
# 10.0.2.2 is the emulator's alias for the host's loopback.
$A shell settings put global http_proxy 10.0.2.2:$PORT
echo "emulator trusts the proxy CA ($hash.0) and uses proxy 10.0.2.2:$PORT"
