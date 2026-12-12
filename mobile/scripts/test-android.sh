#!/usr/bin/env bash
set -euo pipefail
apk=${1:?Pass the APK to install}
test -s "$apk"
export PATH="$ANDROID_HOME/platform-tools:$PATH"
export ANDROID_SERIAL=emulator-5554
export ANDROID_AVD_HOME="$RUNNER_TEMP/notatnik-avd"
export ANDROID_USER_HOME="$RUNNER_TEMP/notatnik-android-home"
mkdir -p "$ANDROID_AVD_HOME" "$ANDROID_USER_HOME"
sdk="$ANDROID_HOME/cmdline-tools/latest/bin"
log="$RUNNER_TEMP/emulator.log"
emulator_pid=
cleanup() {
  status=$?
  if [[ "$status" != 0 ]]; then
    [[ ! -f "$log" ]] || tail -120 "$log"
    timeout 10 adb logcat -d -t 200 || true
    timeout 10 adb exec-out cat /data/local/tmp/notatnik-screen.xml || true
  fi
  if [[ -n "$emulator_pid" ]]; then kill "$emulator_pid" 2>/dev/null || true; fi
}
trap cleanup EXIT
sudo chmod 666 /dev/kvm
sudo apt-get update -qq
sudo apt-get install -y --no-install-recommends libpulse0 libnss3 libx11-xcb1 libxcb-cursor0 libasound2t64
"$sdk/sdkmanager" "platform-tools" "emulator" "system-images;android-35;google_apis;x86_64"
echo no | "$sdk/avdmanager" create avd --force --name notatnik --path "$ANDROID_AVD_HOME/notatnik.avd" --device pixel_2 --package "system-images;android-35;google_apis;x86_64"
test -s "$ANDROID_AVD_HOME/notatnik.ini"
"$ANDROID_HOME/emulator/emulator" -list-avds
"$ANDROID_HOME/emulator/emulator" -accel-check
adb start-server
"$ANDROID_HOME/emulator/emulator" -avd notatnik -port 5554 -no-window -no-snapshot \
  -no-boot-anim -no-audio -gpu swiftshader -feature -Vulkan -memory 2048 -cores 2 \
  > "$log" 2>&1 &
emulator_pid=$!
boot_deadline=$((SECONDS + 300))
until [[ $(timeout 5 adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r') == 1 ]]; do
  if ! kill -0 "$emulator_pid" 2>/dev/null; then
    echo 'Emulator exited before boot' >&2
    exit 1
  fi
  if (( SECONDS >= boot_deadline )); then
    echo 'Emulator boot timed out' >&2
    exit 1
  fi
  sleep 2
done
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
adb shell settings put global window_animation_scale 0
adb shell settings put global transition_animation_scale 0
adb shell settings put global animator_duration_scale 0
adb install "$apk"
python3 scripts/smoke-android.py
