#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
if [[ $(uname -s) != Darwin ]]; then
    echo "Sputnik's DMG must be packaged on macOS." >&2
    exit 1
fi

case "$(uname -m)" in
    arm64)
        arch=arm64
        rust_arch=aarch64
        python_sha=608715a9847420a9928bdf8d2fb8138b85fdd688880a5f957c25513160597255
        ;;
    x86_64)
        arch=x86_64
        rust_arch=x86_64
        python_sha=c6383b7e07bfda82bde259e716b1a66b57e794601bc883c4a60a14d5685fa995
        ;;
    *) echo "Unsupported Mac architecture." >&2; exit 1 ;;
esac

build_dir=${1:-target/release}
output="$(pwd)/Sputnik-macos-$arch.dmg"
stage=$(mktemp -d)
mounted=false
cleanup() {
    if $mounted; then hdiutil detach "$stage/mount" -force; fi
    rm -rf "$stage"
}
trap cleanup EXIT

app="$stage/Sputnik.app"
contents="$app/Contents"
macos="$contents/MacOS"
resources="$contents/Resources"
mkdir -p "$macos" "$resources/sheet" "$resources/licenses/proofreading"
for executable in sputnik-desktop sputnik-sync; do
    install -m755 "$build_dir/$executable" "$macos/$executable"
    lipo "$macos/$executable" -verify_arch "$arch"
done
install -m644 sheet/math_engine.py "$resources/sheet/"
install -m644 assets/fonts/*-LICENSE.txt "$resources/licenses/"
install -m644 assets/proofreading/*-LICENSE.txt assets/proofreading/README.md \
    "$resources/licenses/proofreading/"

if [[ $arch == arm64 ]]; then
    ditto packaging/parakeet "$stage/parakeet"
    swift_package=(--package-path "$stage/parakeet" --configuration release)
    swift build "${swift_package[@]}" --product sputnik-parakeet --jobs 2
    swift_bin=$(swift build "${swift_package[@]}" --show-bin-path)
    install -m755 "$swift_bin/sputnik-parakeet" "$macos/"
    install -m644 packaging/parakeet/FluidAudio-LICENSE.txt "$resources/licenses/"
    lipo "$macos/sputnik-parakeet" -verify_arch "$arch"
    codesign --force --sign - "$macos/sputnik-parakeet"
fi

python_version=3.12.16
python_release=20261215
python_tag="cpython-${python_version}%2B${python_release}-$rust_arch-apple-darwin-install_only_stripped.tar.gz"
python_archive="$stage/python.tar.gz"
curl --fail --location --retry 3 --silent --show-error \
    "https://github.com/astral-sh/python-build-standalone/releases/download/$python_release/$python_tag" \
    --output "$python_archive"
printf '%s  %s\n' "$python_sha" "$python_archive" | shasum -a 256 -c
tar -xzf "$python_archive" -C "$resources"
python="$resources/python/bin/python3"
"$python" -m pip install --disable-pip-version-check --no-cache-dir --no-compile \
    -r sheet/requirements.txt 'mpmath==1.3.0'

python3 packaging/macos-dmg.py icon "$stage/icon.png"
iconset="$stage/Sputnik.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$stage/icon.png" --out "$iconset/icon_${size}x$size.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$stage/icon.png" --out "$iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$resources/Sputnik.icns"

python3 - "$contents/Info.plist" <<'PY'
import os
import plistlib
import sys
import tomllib

with open("Cargo.toml", "rb") as manifest:
    version = tomllib.load(manifest)["package"]["version"]
with open(sys.argv[1], "wb") as plist:
    plistlib.dump({
        "CFBundleDisplayName": "Sputnik",
        "CFBundleName": "Sputnik",
        "CFBundleExecutable": "sputnik-desktop",
        "CFBundleIdentifier": "pl.notatnik.desktop",
        "CFBundleIconFile": "Sputnik.icns",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": os.environ.get("GITHUB_RUN_NUMBER", version),
        "LSMinimumSystemVersion": "15.0",
        "NSHighResolutionCapable": True,
        "NSMicrophoneUsageDescription": "Sputnik używa mikrofonu do nagrywania wiadomości głosowych.",
        "NSLocalNetworkUsageDescription": "Sputnik synchronizuje notatniki z Twoimi urządzeniami w sieci lokalnej.",
    }, plist)
PY
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$macos/sputnik-sync"
codesign --force --sign - "$app"

python3 packaging/macos-dmg.py build "$app" "$stage/Sputnik.dmg" "$stage/background.png"
hdiutil verify "$stage/Sputnik.dmg"
mkdir "$stage/mount"
hdiutil attach "$stage/Sputnik.dmg" -readonly -nobrowse -mountpoint "$stage/mount"
mounted=true
test "$(readlink "$stage/mount/Applications")" = /Applications
test -s "$stage/mount/.DS_Store"
installed="$stage/Installed Apps/Sputnik.app"
mkdir -p "$(dirname "$installed")"
ditto "$stage/mount/Sputnik.app" "$installed"
hdiutil detach "$stage/mount"
mounted=false
codesign --verify --deep --strict "$installed"
if [[ $arch == arm64 ]]; then
    case "$("$installed/Contents/MacOS/sputnik-parakeet" --probe)" in
        ane|gpu|unavailable) ;;
        *) echo "Could not probe Core ML from the installed bundle." >&2; exit 1 ;;
    esac
fi
installed_resources="$installed/Contents/Resources"
printf '%s' '{"scopes":[["2 + 3"]]}' | "$installed_resources/python/bin/python3" -B \
    "$installed_resources/sheet/math_engine.py" | python3 -c \
    'import json, sys; assert json.load(sys.stdin)[0][0]["value"] == "5"'
mv -f "$stage/Sputnik.dmg" "$output"
