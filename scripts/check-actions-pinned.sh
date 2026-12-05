#!/usr/bin/env bash
# Fails when a workflow uses someone else's action by a tag or a branch. A tag can be moved to other code, and these jobs hold the
# signing keys and the update key: only a commit hash stays what it was. GitHub's own actions (actions/*) and the ones in this repo
# are left alone. Usage: scripts/check-actions-pinned.sh [folder, default .github]
set -euo pipefail
cd "$(dirname "$0")/.."
dir="${1:-.github}"
loose=$(grep -rnE 'uses:[[:space:]]' "$dir" \
  | grep -vE 'uses:[[:space:]]+(\./|actions/)' \
  | grep -vE 'uses:[[:space:]]+[^@[:space:]]+@[0-9a-f]{40}([[:space:]]|$)' || true)
if [ -n "$loose" ]; then
  echo "Not pinned to a commit (use the 40 character hash, with the version in a comment):" >&2
  echo "$loose" >&2
  exit 1
fi
