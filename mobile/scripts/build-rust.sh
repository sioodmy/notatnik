#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../modules/notatnik-core/rust"

case "${1:-}" in
  android)
    # Match Expo's default reactNativeArchitectures and minimum Android API.
    rustup target add armv7-linux-androideabi aarch64-linux-android i686-linux-android x86_64-linux-android
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
    export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
    cargo ndk --platform 24 -t armeabi-v7a -t arm64-v8a -t x86 -t x86_64 \
      -o ../android/src/main/jniLibs build --release --lib --locked
    ;;
  ios-simulator|ios-device)
    case "$1:$(uname -m)" in
      ios-simulator:arm64) target=aarch64-apple-ios-sim ;;
      ios-simulator:x86_64) target=x86_64-apple-ios ;;
      ios-device:*) target=aarch64-apple-ios ;;
      *) echo "Unsupported simulator architecture" >&2; exit 1 ;;
    esac
    IPHONEOS_DEPLOYMENT_TARGET=15.1
    export IPHONEOS_DEPLOYMENT_TARGET
    rustup target add "$target"
    cargo rustc --locked --release --target "$target" --target-dir target --lib --crate-type staticlib
    # CocoaPods resolves vendored libraries during pod install, before xcodebuild.
    cp "target/$target/release/libnotatnik_mobile.a" ../ios/
    ;;
  *)
    echo "Usage: bash scripts/build-rust.sh android|ios-simulator|ios-device" >&2
    exit 2
    ;;
esac
