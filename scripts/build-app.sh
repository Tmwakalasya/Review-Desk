#!/bin/sh
# Build build/Review Desk.app: the Rust core, the SwiftUI app, and the CLI.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
export MACOSX_DEPLOYMENT_TARGET=15.0

cargo build --manifest-path "$root/Cargo.toml" --release --locked --lib --bin review-desk
swift build --package-path "$root/app" -c release
bin=$(swift build --package-path "$root/app" -c release --show-bin-path)

app="$root/build/Review Desk.app"
if [ -n "${REVIEW_DESK_BUNDLE_DEADCHECK:-}" ]; then
    test -x "$REVIEW_DESK_BUNDLE_DEADCHECK" || { echo "Expected an executable Deadcheck binary" >&2; exit 1; }
fi
# Assemble from scratch so no stale file from an older build ends up signed (or unsigned).
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin/ReviewDesk" "$app/Contents/MacOS/ReviewDesk"
# Executables in a signed bundle belong in Contents/MacOS.
cp "$root/target/release/review-desk" "$app/Contents/MacOS/review-desk"
if [ -n "${REVIEW_DESK_BUNDLE_DEADCHECK:-}" ]; then
    cp "$REVIEW_DESK_BUNDLE_DEADCHECK" "$app/Contents/MacOS/deadcheck"
    codesign --force --sign - "$app/Contents/MacOS/deadcheck"
fi
cp "$root/app/Resources/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
cp -R "$bin/ReviewDesk_ReviewDesk.bundle" "$app/Contents/Resources/"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundleExecutable</key><string>ReviewDesk</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundleIdentifier</key><string>io.github.tmwakalasya.ReviewDesk</string>
    <key>CFBundleName</key><string>Review Desk</string>
    <key>CFBundleDisplayName</key><string>Review Desk</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>LSMinimumSystemVersion</key><string>15.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
# Ad-hoc signature for local runs; scripts/package.sh re-signs with a Developer ID.
codesign --force --sign - "$app" >/dev/null 2>&1
echo "$app"
