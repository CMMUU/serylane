#!/usr/bin/env bash
# Dedicated GitHub Actions token only. Do not trigger push/release mirrors.
set -euo pipefail
[[ "$GITHUB_ACTIONS" == true && "$GITHUB_REPOSITORY" == CMMUU/serylane ]]
[[ "$GITHUB_REF" == refs/heads/dev/preview-native-formats && "$GITHUB_ACTOR" == CMMUU ]]
[[ "$(git rev-parse HEAD)" == "$GITHUB_SHA" ]]
api="repos/$GITHUB_REPOSITORY"
tag=gpui-preview-0.1.3
stable_baseline() {
  gh api "$api/releases/latest" > "$RUNNER_TEMP/stable.json"
  jq -e '.id == 466096829 and .tag_name == "v0.7.54" and (.assets|length) == 50' "$RUNNER_TEMP/stable.json"
  jq -cS '[.assets[]|{id,name,size,digest}]|sort_by(.id)' "$RUNNER_TEMP/stable.json" > "$RUNNER_TEMP/assets.json"
  echo "c9342590bcefd0de8fb3161dc238a62bfb2d61a68d4bc944f73daf2d14a1589c  $RUNNER_TEMP/assets.json" | sha256sum -c -
}
verify_all() {
  python3 scripts/direct/release_set.py "$1"
}
# The owner must select a completed, same-SHA, fully green run. The build
# workflow has read-only permissions and never invokes this script.
: "${ACCEPTED_RUN_ID:?successful native run required}"
gh api "$api/actions/runs/$ACCEPTED_RUN_ID" | jq -e --arg sha "$GITHUB_SHA" '
  .head_sha==$sha and .head_branch=="dev/preview-native-formats" and
  .path==".github/workflows/kingfish-native.yml" and .conclusion=="success"'
gh api "$api/actions/runs/$ACCEPTED_RUN_ID/jobs?per_page=100" | jq -e '
  [.jobs[]|select(.name|startswith("acceptance ("))]|length==8 and all(.conclusion=="success")'
stable_baseline
verify_all packages
[[ "$(gh api "$api/git/ref/heads/dev/preview-native-formats" --jq .object.sha)" == "$GITHUB_SHA" ]]
gh api "$api/git/matching-refs/tags/$tag" | jq -e 'length == 0'
gh api --paginate "$api/releases?per_page=100" --jq '.[].tag_name' > "$RUNNER_TEMP/releases"
if grep -Fxq "$tag" "$RUNNER_TEMP/releases"; then exit 1; fi
# Create-only ref. Never replace a tag, an existing release or any asset.
gh api --method POST "$api/git/refs" -f ref="refs/tags/$tag" -f sha="$GITHUB_SHA" --silent
[[ "$(gh api "$api/git/ref/tags/$tag" --jq .object.sha)" == "$GITHUB_SHA" ]]
id=$(gh api --method POST "$api/releases" -f tag_name="$tag" -f target_commitish="$GITHUB_SHA" \
  -f name="Serylane GPUI Preview 0.1.3" -F body=@scripts/direct/INSTALL.zh-CN.md \
  -F draft=true -F prerelease=true -f make_latest=false --jq .id)
for file in packages/*; do
  gh api --method POST "https://uploads.github.com/$api/releases/$id/assets?name=${file##*/}" \
    -H 'Content-Type: application/octet-stream' --input "$file" > "$RUNNER_TEMP/asset.json"
  [[ "$(jq -r .digest "$RUNNER_TEMP/asset.json")" == "sha256:$(sha256sum "$file" | cut -d' ' -f1)" ]]
done
stable_baseline
gh api "$api/releases/$id" | jq -e --arg tag "$tag" '.tag_name==$tag and .draft and .prerelease and (.assets|length)==28'
[[ "$(gh api "$api/git/ref/tags/$tag" --jq .object.sha)" == "$GITHUB_SHA" ]]
gh api --method PATCH "$api/releases/$id" -F draft=false -F prerelease=true -f make_latest=false --jq .html_url
gh api "$api/releases/tags/$tag" | jq -e --arg id "$id" '(.id|tostring)==$id and .prerelease and (.draft|not) and (.assets|length)==28'
stable_baseline
mkdir public
for file in packages/*; do
  curl --proto '=https' --retry 5 --retry-all-errors -fsSL "https://github.com/$GITHUB_REPOSITORY/releases/download/$tag/${file##*/}" -o "public/${file##*/}"
  cmp "$file" "public/${file##*/}"
done
verify_all public
