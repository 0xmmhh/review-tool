#!/bin/sh
# Install Review.app from the latest GitHub release (T-170).
#   curl -fsSL https://github.com/0xmmhh/review-tool/releases/latest/download/install.sh | sh
# Puts Review.app in ~/Applications and a `review` command in ~/.local/bin.
# Overrides, for tests and forks: REVIEW_REPO, REVIEW_VERSION, REVIEW_BASE_URL, REVIEW_APPS_DIR, REVIEW_BIN_DIR.
set -eu

REPO=${REVIEW_REPO:-0xmmhh/review-tool}
# The release workflow writes the tag here, since /latest skips prereleases.
VERSION=${REVIEW_VERSION:-latest}
case "$VERSION" in
    latest) RELEASE=latest/download ;;
    *) RELEASE=download/$VERSION ;;
esac
BASE=${REVIEW_BASE_URL:-https://github.com/$REPO/releases/$RELEASE}
APPS=${REVIEW_APPS_DIR:-$HOME/Applications}
BIN=${REVIEW_BIN_DIR:-$HOME/.local/bin}

die() { echo "install: $*" >&2; exit 1; }

[ "$(uname -s)" = Darwin ] || die "this script installs the macOS app; on Windows run install.ps1 (see the README)."
case "$(uname -m)" in
    arm64) ARCH=arm64 ;;
    x86_64) ARCH=x86_64 ;;
    *) die "unsupported CPU: $(uname -m)" ;;
esac

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
ZIP="Review-$ARCH.zip"

echo "Downloading $ZIP ..."
curl -fsSL "$BASE/$ZIP" -o "$tmp/$ZIP" || die "could not download $BASE/$ZIP"
curl -fsSL "$BASE/SHA256SUMS" -o "$tmp/SHA256SUMS" || die "could not download SHA256SUMS"

# The file must match the published checksum.
want=$(grep " $ZIP\$" "$tmp/SHA256SUMS" | awk '{print $1}')
[ -n "$want" ] || die "$ZIP is not in SHA256SUMS"
have=$(shasum -a 256 "$tmp/$ZIP" | awk '{print $1}')
[ "$want" = "$have" ] || die "checksum mismatch for $ZIP"

ditto -x -k "$tmp/$ZIP" "$tmp/out"
[ -d "$tmp/out/Review.app" ] || die "the archive has no Review.app"
# curl sets no quarantine flag; clear one if a proxy or a tool added it.
xattr -dr com.apple.quarantine "$tmp/out/Review.app" 2>/dev/null || true

mkdir -p "$APPS" "$BIN"
rm -rf "$APPS/Review.app"
mv "$tmp/out/Review.app" "$APPS/Review.app"
ln -sf "$APPS/Review.app/Contents/MacOS/review" "$BIN/review"

echo "Installed $APPS/Review.app and $BIN/review"
command -v gh >/dev/null 2>&1 || echo "Next: brew install gh && gh auth login   (Review reads GitHub through the gh CLI)"
case ":$PATH:" in
    *":$BIN:"*) ;;
    *) echo "Add $BIN to your PATH to use the \`review\` command." ;;
esac
echo "Open it with: open \"$APPS/Review.app\""
