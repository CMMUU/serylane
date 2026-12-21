#!/bin/bash
# Only run in a fresh macOS CI job, after the six native jobs passed.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == macOS ]]
bash ../scripts/check-apple-release-env.sh
umask 077
work=$(mktemp -d "$RUNNER_TEMP/gpui-sign.XXXXXX")
chain="$work/signing.keychain-db"
cleanup() {
  security delete-keychain "$chain" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
archives=(target/preview/serylane-gpui-preview-0.1.0-darwin-*.zip)
[[ ${#archives[@]} == 1 && -f ${archives[0]} ]]
archive=${archives[0]}
(cd target/preview && shasum -a 256 -c ./*.zip.sha256)
mkdir "$work/package"
ditto -x -k "$archive" "$work/package"
app="$work/package/Serylane GPUI Preview.app"
bash verify-preview-macos.sh "$app" qa
password=$(openssl rand -hex 32)
security create-keychain -p "$password" "$chain"
security unlock-keychain -p "$password" "$chain"
security set-keychain-settings -lut 3600 "$chain"
printf '%s' "$APPLE_CERTIFICATE" | base64 -D > "$work/id.p12"
security import "$work/id.p12" -k "$chain" -P "$APPLE_CERTIFICATE_PASSWORD" -T /usr/bin/codesign >/dev/null
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$chain" >/dev/null
security list-keychains -d user -s "$chain" "$HOME/Library/Keychains/login.keychain-db"
codesign --force --keychain "$chain" --sign "$APPLE_SIGNING_IDENTITY" --options runtime --timestamp "$app"
bash verify-preview-macos.sh "$app" identity
ditto -c -k --keepParent "$app" "$work/submit.zip"
printf '%s' "$APPLE_API_KEY_P8" > "$work/notary.p8"
xcrun notarytool submit "$work/submit.zip" --wait --timeout 30m --key "$work/notary.p8" \
  --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" --output-format json > "$work/status.json"
python3 - "$work/status.json" <<'PY'
import json, sys
with open(sys.argv[1]) as f:
    result = json.load(f)
print("Apple notarization", result["id"], result["status"])
if result["status"] != "Accepted":
    sys.exit(1)
PY
xcrun stapler staple "$app"
bash verify-preview-macos.sh "$app" release
ditto -c -k --sequesterRsrc "$work/package" "$work/final.zip"
mv "$work/final.zip" "$archive"
(cd target/preview && shasum -a 256 ./*.zip | sed 's|  ./|  |' > "$(basename "$archive").sha256")
