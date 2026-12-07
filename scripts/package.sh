#!/bin/sh
# Zip the Mac app and the command-line tool for a GitHub release:
#   dist/review-desk-<version>-macos-<arch>.zip
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
arch=$(uname -m)
name="review-desk-$version-macos-$arch"
zip="$root/dist/$name.zip"
if [ -e "$zip" ]; then
    echo "package.sh: $zip already exists" >&2
    exit 1
fi
"$root/scripts/build-app.sh" >/dev/null
stage=$(mktemp -d "${TMPDIR:-/tmp}/review-desk-package.XXXXXX")/$name
mkdir -p "$stage" "$root/dist"
ditto "$root/build/Review Desk.app" "$stage/Review Desk.app"
cp "$root/target/release/review-desk" "$stage/review-desk"
cat > "$stage/INSTALL.txt" <<TXT
Review Desk $version for macOS ($arch)

1. Move "Review Desk.app" to Applications. The app is not signed yet, so the
   first time, right-click it and choose Open.
2. Put the command-line tool on your PATH so agents can call it:
       mkdir -p ~/.local/bin && cp review-desk ~/.local/bin/
   (and add ~/.local/bin to PATH if it isn't already).
3. Tell your agent how to use it:
       review-desk guide >> CLAUDE.md

https://tmwakalasya.github.io/Review-Desk/
TXT
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$stage" "$zip"
echo "$zip"
