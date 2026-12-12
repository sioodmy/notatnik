#!/usr/bin/env bash
# Archive and export for registered iPhones on a fresh macOS CI runner.
set -euo pipefail
umask 077
work=$(mktemp -d "$RUNNER_TEMP/notatnik-signing.XXXXXX")
chain="$work/signing.keychain-db"
installed_profile=
cleanup() {
  security delete-keychain "$chain" >/dev/null 2>&1 || true
  if [[ -n "$installed_profile" ]]; then rm -f "$installed_profile"; fi
  rm -rf "$work"
}
trap cleanup EXIT

printf '%s' "${IOS_CERTIFICATE_BASE64:?Missing distribution certificate}" | base64 -D > "$work/identity.p12"
printf '%s' "${IOS_PROFILE_BASE64:?Missing ad hoc provisioning profile}" | base64 -D > "$work/profile.mobileprovision"
pass=$(openssl rand -hex 32)
security create-keychain -p "$pass" "$chain"
security set-keychain-settings -lut 7200 "$chain"
security unlock-keychain -p "$pass" "$chain"
security import "$work/identity.p12" -k "$chain" -P "${IOS_CERTIFICATE_PASSWORD:?Missing certificate password}" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple: -k "$pass" "$chain" >/dev/null
security list-keychains -d user -s "$chain" "$HOME/Library/Keychains/login.keychain-db"
security cms -D -i "$work/profile.mobileprovision" > "$work/profile.plist"
team=$(/usr/libexec/PlistBuddy -c 'Print TeamIdentifier:0' "$work/profile.plist")
profile=$(/usr/libexec/PlistBuddy -c 'Print UUID' "$work/profile.plist")
[[ "$profile" =~ ^[[:xdigit:]-]{36}$ && "$team" =~ ^[[:alnum:]]+$ ]]
profiles="$HOME/Library/Developer/Xcode/UserData/Provisioning Profiles"
mkdir -p "$profiles"
installed_profile="$profiles/$profile.mobileprovision"
cp "$work/profile.mobileprovision" "$installed_profile"

# Limit provisioning to the application target. Pods have their own settings.
TEAM_ID="$team" PROFILE_ID="$profile" node <<'JS'
const fs = require('node:fs');
const path = 'ios/Notatnik.xcodeproj/project.pbxproj';
const project = require('xcode').project(path);
project.parseSync();
for (const [key, value] of Object.entries({
  CODE_SIGN_STYLE: 'Manual', CODE_SIGN_IDENTITY: '"Apple Distribution"',
  DEVELOPMENT_TEAM: process.env.TEAM_ID, PROVISIONING_PROFILE_SPECIFIER: process.env.PROFILE_ID,
})) project.updateBuildProperty(key, value, 'Release', 'Notatnik');
fs.writeFileSync(path, project.writeSync());
JS
xcodebuild -workspace ios/Notatnik.xcworkspace -scheme Notatnik -configuration Release \
  -destination 'generic/platform=iOS' -archivePath "$RUNNER_TEMP/Notatnik.xcarchive" STRIP_INSTALLED_PRODUCT=NO archive

python3 - "$work/export.plist" "$team" "$profile" <<'PY'
import plistlib, sys
with open(sys.argv[1], "wb") as file:
    plistlib.dump({"method": "release-testing", "signingStyle": "manual",
                   "teamID": sys.argv[2], "provisioningProfiles": {"pl.notatnik.app": sys.argv[3]}}, file)
PY
xcodebuild -exportArchive -archivePath "$RUNNER_TEMP/Notatnik.xcarchive" \
  -exportOptionsPlist "$work/export.plist" -exportPath "$work/export"
cp "$work/export/Notatnik.ipa" Notatnik.ipa
