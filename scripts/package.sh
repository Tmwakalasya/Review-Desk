#!/bin/sh
# Zip the Mac app and the command-line tool for a GitHub release:
#   dist/review-desk-<version>-macos-<arch>.zip
#
# Signing and notarization happen when they can:
#   - a "Developer ID Application" certificate in the keychain (or set
#     REVIEW_DESK_SIGN_IDENTITY to a certificate name or SHA-1 hash), and
#   - notary credentials stored with:
#       xcrun notarytool store-credentials review-desk --apple-id ... --team-id ...
#     (or set REVIEW_DESK_NOTARY_PROFILE to another profile name).
# Without them the zip is still built, ad-hoc signed, with a warning.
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
identity=${REVIEW_DESK_SIGN_IDENTITY:-$(security find-identity -v -p codesigning |
    grep '"Developer ID Application' | grep -v CSSMERR | head -1 | awk '{print $2}')}
profile=${REVIEW_DESK_NOTARY_PROFILE:-review-desk}

"$root/scripts/build-app.sh" >/dev/null
work=$(mktemp -d "${TMPDIR:-/tmp}/review-desk-package.XXXXXX")
stage="$work/$name"
app="$stage/Review Desk.app"
mkdir -p "$stage" "$root/dist"
ditto "$root/build/Review Desk.app" "$app"

notarized=no
if [ -n "$identity" ]; then
    # Inside out: the nested tool first, then the bundle that seals it.
    if [ -f "$app/Contents/MacOS/deadcheck" ]; then
        codesign --force --options runtime --timestamp --sign "$identity" "$app/Contents/MacOS/deadcheck"
    fi
    for target in "$app/Contents/MacOS/review-desk" "$app"; do
        codesign --force --options runtime --timestamp --sign "$identity" "$target"
    done
    codesign --verify --strict "$app"
    if xcrun notarytool history --keychain-profile "$profile" >/dev/null 2>&1; then
        ditto -c -k --keepParent "$app" "$work/notarize.zip"
        xcrun notarytool submit "$work/notarize.zip" --keychain-profile "$profile" \
            --wait --output-format json >"$work/notary.json"
        status=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["status"])' "$work/notary.json")
        if [ "$status" != "Accepted" ]; then
            id=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$work/notary.json")
            xcrun notarytool log "$id" --keychain-profile "$profile" >&2
            echo "package.sh: notarization $status" >&2
            exit 1
        fi
        xcrun stapler staple "$app" >/dev/null
        spctl --assess --type execute "$app"
        notarized=yes
    else
        echo "package.sh: warning: no notary profile \"$profile\"; signed but not notarized" >&2
    fi
else
    echo "package.sh: warning: no Developer ID Application certificate; ad-hoc signed only" >&2
fi

# The standalone tool is the same signed binary as the one inside the app.
cp "$app/Contents/MacOS/review-desk" "$stage/review-desk"
if [ "$notarized" = yes ]; then
    open_step='1. Move "Review Desk.app" to Applications and open it.'
else
    open_step='1. Move "Review Desk.app" to Applications. The app is not notarized, so the
   first time, right-click it and choose Open.'
fi
cat > "$stage/INSTALL.txt" <<TXT
Review Desk $version for macOS ($arch)

$open_step
2. Choose "Try a sample review" to learn the review loop.
3. Choose "Set up my project", select your Git folder and agent, then preview
   and apply the instruction changes. Existing users: Review > Set Up Project.
4. Paste the handoff prompt into a fresh agent session in that project.
   The app includes the CLI; this setup does not require changing your PATH.
5. Enable notifications in Review Desk > Settings if you want macOS alerts.
   Closing the window keeps the app watching. Quit stops notifications.

Optional terminal setup:
   Put the standalone command-line tool on your PATH:
       mkdir -p ~/.local/bin && cp review-desk ~/.local/bin/
   (and add ~/.local/bin to PATH if it isn't already).
   From your Git project, preview and install the agent instructions:
       review-desk init --agent both --preview
       review-desk init --agent both

https://tmwakalasya.github.io/Review-Desk/
TXT
ditto -c -k --norsrc --noextattr --noqtn --keepParent "$stage" "$zip"
echo "$zip (signed: ${identity:+yes}${identity:-no}, notarized: $notarized)"
