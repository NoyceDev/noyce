#!/usr/bin/env bash
# Runs inside the Android emulator job: daemon + noyce_device against the emulator.
set -euo pipefail
adb wait-for-device
adb shell 'while [ "$(getprop sys.boot_completed)" != "1" ]; do sleep 2; done'
adb devices -l
mkdir -p device-artifacts
APK=$(find fixtures/device/sample-android/build/outputs/apk/debug -name '*.apk' | head -n 1)
node scripts/ci/device-smoke.mjs --binary "$PWD/target/debug/noyce" --platform android --device emulator-5554 --app dev.noyce.sample --apk "$APK" --repo "$PWD" --out device-artifacts
adb exec-out screencap -p > device-artifacts/android-final.png
