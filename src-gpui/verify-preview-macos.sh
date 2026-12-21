#!/bin/bash
# Read-only checks. Never sign, submit, staple or alter the user's keychain.
set -euo pipefail
app=${1:?Expected path to Serylane GPUI Preview.app}
mode=${2:-release}
[[ $(basename "$app") == 'Serylane GPUI Preview.app' && ! -L "$app" ]]
plist="$app/Contents/Info.plist"
[[ $(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$plist") == com.cmmuu.serylane.gpui.preview ]]
[[ $(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$plist") == serylane-gpui-preview ]]
binary="$app/Contents/MacOS/serylane-gpui-preview"
[[ -x "$binary" && -f "$binary" && ! -L "$binary" ]]
[[ ! -e "$app/Contents/Library" ]]
[[ $(find "$app/Contents/MacOS" -mindepth 1 | wc -l) -eq 1 ]]
codesign --verify --deep --strict "$app"
case "$mode" in
  qa) echo 'QA layout and signature integrity only'; exit 0 ;;
  identity|release) ;;
  *) exit 2 ;;
esac
: "${APPLE_TEAM_ID:?Expected Apple team required}"
requirement='=anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists'
codesign --verify --deep --strict -R "$requirement" "$app"
details=$(codesign -dv --verbose=4 "$app" 2>&1)
grep -Fxq "TeamIdentifier=$APPLE_TEAM_ID" <<< "$details"
grep -Fq '(runtime)' <<< "$details"
grep -q '^Timestamp=' <<< "$details"
echo 'Verified Developer ID, team, hardened runtime and timestamp'
if [[ $mode == release ]]; then
  xcrun stapler validate "$app"
  spctl --assess --type execute --verbose=2 "$app"
fi
