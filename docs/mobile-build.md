# Sputnik mobile builds

The Expo SDK 55 app needs its own native binary. Expo Go does not contain
`NotatnikCore`. The **Mobile** workflow runs on changes to `mobile/`, `core/`
or the workflow, and can also be run manually. It needs no developer signing
credentials, Expo account or server.

## GitHub Releases

A push to main builds a Release APK, signs it with the repository's Android
release key, packages an iPhone IPA, and publishes both files with SHA-256
checksums in a GitHub prerelease.
A manual Mobile run with **publish_release** also publishes these files.

The Android signing secrets are ANDROID_KEYSTORE_BASE64, ANDROID_KEY_ALIAS,
ANDROID_STORE_PASSWORD and ANDROID_KEY_PASSWORD. Keep the key for app updates.
The repository must have these secrets before a main-branch release can finish.

Without Apple credentials the iPhone download is Sputnik-unsigned.ipa. Sign it
with an Apple account using an iOS signing tool before installing it. A manual
run with **sign_ios** uses the distribution certificate and provisioning profile
described below and publishes Sputnik.ipa instead.

If the Android and iOS build jobs succeeded and the release still needs to be
published, run **Publish existing mobile build** with that Mobile run's numeric ID.
It verifies the source build and publishes the original binaries under the
original build tag.

## Using the artifacts

Download the artifact from a successful Actions run and extract it.

- `Sputnik-android-standalone-test`: install `app-release.apk` with
  `adb install -r app-release.apk`. It includes the JS bundle, so no Metro is
  needed. The generated Expo project signs this **test build** with the public
  debug key, not a production key. Don't use it for sensitive data or publish it.
- `Sputnik-android-debug` from pull request builds: install `app-debug.apk` for development. From
  `mobile/` run `npm ci`, `adb reverse tcp:8081 tcp:8081`, then
  `npx expo start --dev-client` and open the app on the attached device.
- `Sputnik-ios-simulator`: on an Apple Silicon Mac with Xcode, extract
  `Sputnik-simulator.zip` with `ditto -x -k Sputnik-simulator.zip .`.
  Boot a compatible iOS Simulator, then run `xcrun simctl install booted Sputnik.app`
  and `xcrun simctl launch booted pl.notatnik.app`. The unsigned Release build
  embeds JS. It is neither a device IPA nor an App Store archive.
- `Sputnik-ios-device`: extract `Sputnik-device.zip` with `ditto -x -k`.
  The resulting unsigned arm64 Xcode archive contains the native app, Rust
  bridge and embedded JS. To install on a phone, sign and export with your
  Apple team and a provisioning profile for `pl.notatnik.app`.
- `Sputnik-ios-signed`: select **sign_ios** on a manual run to export an IPA
  for registered iPhones. Set `IOS_CERTIFICATE_BASE64` to the base64-encoded
  Apple Distribution PKCS#12, `IOS_CERTIFICATE_PASSWORD` to its password, and
  `IOS_PROFILE_BASE64` to the base64-encoded ad hoc profile for the app. The
  device archive from that run is signed as well.
- `Sputnik-android-signed`: on a manual run select **sign_android**.
  Configure repository secrets `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEY_ALIAS`,
  `ANDROID_STORE_PASSWORD` and `ANDROID_KEY_PASSWORD`. The job signs a copy of
  the standalone APK and verifies its signature before uploading it. Keep the
  same signing key for future updates.

These builds share the app ID `pl.notatnik.app`. Uninstalling or clearing
storage removes the local library. Export a backup before doing so.

## Building locally

Use Node 22, npm, current stable Rust via rustup and the full repository
(the Rust bridge has a path dependency on `core/`). All commands below start
in `mobile/`:

```sh
npm ci
npm run typecheck
npm test
node scripts/check-autolinking.mjs
cargo test --locked --manifest-path modules/notatnik-core/rust/Cargo.toml
```

The lockfile under `modules/notatnik-core/rust/` belongs to the mobile binary.
After changing core dependencies, rerun its tests without `--locked` and
include any lockfile updates. Rebuild the Rust libraries after changes to the
bridge or core; Metro reloads only JavaScript.

### Android

Install JDK 17 and Android SDK command-line tools, set `ANDROID_HOME`, and
accept Android SDK licenses. Use a host supported by the Android NDK.

```sh
"$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" \
  "ndk;27.1.12297006" "platforms;android-36" "build-tools;36.0.0" "cmake;3.22.1"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.1.12297006"
cargo install cargo-ndk --version 4.1.2 --locked
npx expo prebuild --platform android --no-install
bash scripts/build-rust.sh android
(cd android && ./gradlew :app:assembleDebug :app:assembleRelease)
```

The script installs Rust targets for `armeabi-v7a`, `arm64-v8a`, `x86` and
`x86_64`, then builds API 24+ libraries into the module's `android/src/main/jniLibs`.
Gradle checks that each requested ABI has a library. CI additionally runs
`scripts/check-apk.py` (Python 3 and GNU `readelf`) on both APKs in
`android/app/build/outputs/apk/` to check the actual ELF architectures and
JNI export, and verifies the standalone bundle.

### iOS

Use macOS with Xcode 26.4 or newer, a simulator runtime and CocoaPods. The app requires iOS or iPadOS 17 or newer. Build the archive
**before** installing pods so CocoaPods can discover the vendored library.

```sh
npx expo prebuild --platform ios --no-install
bash scripts/build-rust.sh ios-simulator
pod install --project-directory=ios
xcodebuild -workspace ios/Sputnik.xcworkspace -scheme Sputnik \
  -configuration Release -sdk iphonesimulator -destination 'generic/platform=iOS Simulator' \
  -derivedDataPath ios/build ARCHS="$(uname -m)" \
  CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO build
```

The output is `ios/build/Build/Products/Release-iphonesimulator/Sputnik.app`.
CI checks both Rust symbols in the linked executable and the embedded JS file.
The archive contains one platform/architecture at a time. For a physical
device, rebuild with `bash scripts/build-rust.sh ios-device`, reinstall pods
and use Xcode with your own team/signing configuration. Rebuild for the
simulator when switching back.

### Canvas on iPad

The canvas editor uses native Apple Pencil input on iPad. iPhone and Android
show synced page previews. A physical iPad runs GLM-OCR through Metal and
MLX Swift. Using OCR for the first time downloads approximately 1.25 GB of
verified model files into the app's local model directory. Subsequent
recognition and SymPy calculations work offline. The iOS simulator can edit
a canvas with finger or pointer input and run the math engine.

## Bridge and storage

`src/native.ts` exchanges JSON with the local Expo module following the
[client API](api.md). Swift uses the C ABI and frees each returned buffer;
Kotlin calls the JNI entry point. Each platform runs requests on a dedicated
serial queue. One Rust engine lives for the process, with no path supplied by
JS. It uses Android's `noBackupFilesDir/notatnik` or the iOS sandbox's
`Library/Application Support/Notatnik` excluded from backup. The bridge does
not log commands, results or credentials.
