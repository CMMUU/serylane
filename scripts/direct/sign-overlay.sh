#!/bin/bash
# Only run in a fresh macOS CI job, after the six native jobs passed.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == macOS ]]
bash scripts/check-apple-release-env.sh
umask 077
work=$(mktemp -d "$RUNNER_TEMP/gpui-sign.XXXXXX")
chain="$work/signing.keychain-db"
cleanup() {
  security delete-keychain "$chain" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
password=$(openssl rand -hex 32)
security create-keychain -p "$password" "$chain"
security unlock-keychain -p "$password" "$chain"
security set-keychain-settings -lut 3600 "$chain"
printf '%s' "$APPLE_CERTIFICATE" | base64 -D > "$work/id.p12"
security import "$work/id.p12" -k "$chain" -P "$APPLE_CERTIFICATE_PASSWORD" -T /usr/bin/codesign >/dev/null
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$chain" >/dev/null
security list-keychains -d user -s "$chain" "$HOME/Library/Keychains/login.keychain-db"
sign_binary() {
  codesign --force --keychain "$chain" --sign "$APPLE_SIGNING_IDENTITY" --options runtime --timestamp "$1"
  codesign --verify --strict -R '=anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists' "$1"
  details=$(codesign -dv --verbose=4 "$1" 2>&1)
  grep -Fxq "TeamIdentifier=$APPLE_TEAM_ID" <<< "$details"
  grep -Fq '(runtime)' <<< "$details"
  grep -q '^Timestamp=' <<< "$details"
}
if [[ $1 == installer ]]; then
  app=$2
  image=$3
  sign_binary "$app"
  hdiutil create -format UDZO -srcfolder "$(dirname "$app")" "$image"
  codesign --force --keychain "$chain" --sign "$APPLE_SIGNING_IDENTITY" --timestamp "$image"
  codesign --verify --strict "$image"
  printf '%s' "$APPLE_API_KEY_P8" > "$work/notary.p8"
  xcrun notarytool submit "$image" --wait --timeout 30m --key "$work/notary.p8" \
    --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" --output-format json > "$work/status.json"
  jq -e '.status == "Accepted"' "$work/status.json"
  xcrun stapler staple "$image"
  xcrun stapler validate "$image"
  spctl --assess --type open --context context:primary-signature -vv "$image"
  exit 0
fi
if [[ $1 == dashboard ]]; then
  sign_binary src-gpui/target/release/serylane-gpui-preview
  exit 0
fi
[[ $1 == bundle ]]
app="overlay/preview/Serylane GPUI Preview.app"
host=overlay/stable/Serylane.app
bash src-gpui/verify-preview-macos.sh "$app" qa
bash scripts/verify-macos-layout.sh "$host"
sign_binary overlay/stable/Serylane-Install
cp -p overlay/stable/Serylane-Install overlay/preview/Serylane-Install
for helper in mihomo mihomo-tun-helper serylane-login-helper; do
  sign_binary "$host/Contents/MacOS/$helper"
done
sign_binary "$host"
sign_binary "$app"
bash src-gpui/verify-preview-macos.sh "$app" identity
bash scripts/verify-macos-identity.sh "$host"
ditto -c -k --keepParent overlay "$work/submit.zip"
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
for bundle in "$app" "$host"; do
  xcrun stapler staple "$bundle"
  xcrun stapler validate "$bundle"
  spctl --assess --type execute --verbose=2 "$bundle"
done
bash src-gpui/verify-preview-macos.sh "$app" release
bash scripts/verify-macos-identity.sh "$host"
