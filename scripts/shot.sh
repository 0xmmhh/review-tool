#!/bin/sh
# Screenshot of the app's own window (no keystrokes, nothing else on screen):
#   scripts/shot.sh <out.png> [theme-id] [repo]    e.g. scripts/shot.sh /tmp/a.png cursor-dark ~/.review-sandbox
# Runs target/release/review for ~12 s with a local review of <repo>.
set -e
out=${1:?out.png}; theme=${2:-fili-dark}; repo=${3:-$HOME/.review-sandbox}
cd "$(dirname "$0")/.."
bin=$(mktemp -d)/winid; swiftc -O -o "$bin" scripts/winid.swift 2>/dev/null
REVIEW_PALETTE=$theme REVIEW_AGENT_CMD=false REVIEW_START=workspace \
  perl -e 'alarm 12; exec @ARGV' target/release/review "$repo" >/dev/null 2>&1 &
sleep 6
id=$("$bin" "$(pgrep -n -x review)")
screencapture -x -o -l "$id" "$out"
wait || true
