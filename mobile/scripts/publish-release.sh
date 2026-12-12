#!/usr/bin/env bash
set -euo pipefail
cd "${1:?Pass the release directory}"
test -s Notatnik.apk
sha256sum ./*.apk ./*.ipa > SHA256SUMS.txt
cat > "$RUNNER_TEMP/release-notes.md" <<EOF
Android Release APK with the bundled JavaScript and native Rust engine.
Install Notatnik.apk on Android. Future builds use the same release signing key.

Commit ${RELEASE_SHA:-$GITHUB_SHA}
EOF
if [[ -s Notatnik-unsigned.ipa ]]; then
  cat >> "$RUNNER_TEMP/release-notes.md" <<'EOF'

Notatnik-unsigned.ipa contains the iPhone app and requires signing with an Apple account before installation. Use an iOS signing tool or configure the iOS distribution certificate and provisioning profile and run Mobile with sign_ios enabled.
EOF
else
  cat >> "$RUNNER_TEMP/release-notes.md" <<'EOF'

Notatnik.ipa is signed for the devices included in the repository's provisioning profile.
EOF
fi
if gh release view "$TAG" > /dev/null 2>&1; then
  gh release upload "$TAG" ./*.apk ./*.ipa ./SHA256SUMS.txt --clobber
else
  gh release create "$TAG" ./*.apk ./*.ipa ./SHA256SUMS.txt \
    --target "${RELEASE_SHA:-$GITHUB_SHA}" --title "Notatnik mobile build $BUILD_NUMBER" \
    --notes-file "$RUNNER_TEMP/release-notes.md" --prerelease
fi
gh release view "$TAG" --json url --jq .url >> "$GITHUB_STEP_SUMMARY"
