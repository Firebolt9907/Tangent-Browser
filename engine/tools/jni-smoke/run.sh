#!/usr/bin/env bash
# Builds the JNI binding for the host and drives it from a JVM through the exact JNI names the
# Android app uses. Validates argument/return marshalling and handle lifetime (not Surface output).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cd "$here/../.."
cargo build -q --release -p tangent-engine-android
out="$(mktemp -d)"
javac -d "$out" "$here"/com/firebolt9907/tangentbrowser/engine/tangent/*.java
java -cp "$out" com.firebolt9907.tangentbrowser.engine.tangent.Smoke "$PWD/target/release/libtangent_engine.so"
