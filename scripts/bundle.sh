#!/bin/sh
# Build the release binary and wrap it in target/Review.app (T-093).
# Usage: scripts/bundle.sh [--install]   (--install copies it to ~/Applications)
# REVIEW_TARGET=x86_64-apple-darwin builds for another CPU (release workflow).
set -eu
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
APP=target/Review.app

if [ -n "${REVIEW_TARGET:-}" ]; then
    cargo build --release -p ui --target "$REVIEW_TARGET"
    BIN=target/$REVIEW_TARGET/release/review
else
    cargo build --release -p ui
    BIN=target/release/review
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/review"
if [ -f crates/ui/assets/AppIcon.icns ]; then
    cp crates/ui/assets/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
fi

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Review</string>
    <key>CFBundleDisplayName</key><string>Review</string>
    <key>CFBundleIdentifier</key><string>dev.review.app</string>
    <key>CFBundleExecutable</key><string>review</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

# Ad-hoc signature: enough to run locally (no Developer ID here).
codesign --force --sign - "$APP"
codesign --verify "$APP"
echo "built $APP ($VERSION)"

if [ "${1:-}" = "--install" ]; then
    mkdir -p "$HOME/Applications"
    rm -rf "$HOME/Applications/Review.app"
    cp -R "$APP" "$HOME/Applications/"
    echo "installed $HOME/Applications/Review.app"
fi
