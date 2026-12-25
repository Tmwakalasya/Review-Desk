#!/bin/sh
# One-line installer for the Review Desk CLI (`review-desk`).
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/Tmwakalasya/Review-Desk/main/scripts/install.sh | sh
#   sh scripts/install.sh [--version vX.Y.Z] [--install-dir DIR] [--dry-run]
#
# Environment variables:
#   REVIEW_DESK_INSTALL_DIR  Override installation directory
#                            (default: /usr/local/bin if writable, else $HOME/.local/bin)
set -eu

REPO="Tmwakalasya/Review-Desk"
VERSION=""
DRY_RUN=0
INSTALL_DIR="${REVIEW_DESK_INSTALL_DIR:-}"
TMP_DIR=""
STAGED_BIN=""

usage() {
    cat <<'EOF'
Install the Review Desk CLI (review-desk) from GitHub Releases.

Usage:
  install.sh [--version vX.Y.Z] [--install-dir DIR] [--dry-run] [-h|--help]

Options:
  --version TAG       Install a specific release tag (e.g. v0.9.0; defaults to latest)
  --install-dir DIR   Install directory (overrides REVIEW_DESK_INSTALL_DIR)
  --dry-run           Print detected platform, download URLs, and install path without
                      downloading or writing any files
  -h, --help          Show this help text
EOF
}

die() {
    printf 'review-desk install: %s\n' "$1" >&2
    exit 1
}

cleanup() {
    if [ -n "$STAGED_BIN" ] && [ -e "$STAGED_BIN" ]; then
        rm -f "$STAGED_BIN"
    fi
    if [ -n "$TMP_DIR" ] && [ -d "$TMP_DIR" ]; then
        rm -rf "$TMP_DIR"
    fi
}

trap cleanup EXIT INT TERM HUP

while [ "$#" -gt 0 ]; do
    case "$1" in
        --version)
            [ "$#" -ge 2 ] || die "--version requires a value (e.g. --version v0.9.0)"
            VERSION="$2"
            shift 2
            ;;
        --version=*)
            VERSION="${1#--version=}"
            shift
            ;;
        --install-dir)
            [ "$#" -ge 2 ] || die "--install-dir requires a directory path"
            INSTALL_DIR="$2"
            shift 2
            ;;
        --install-dir=*)
            INSTALL_DIR="${1#--install-dir=}"
            shift
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die "Unknown option: $1 (run with --help for usage)"
            ;;
    esac
done

if [ -n "$VERSION" ]; then
    case "$VERSION" in
        *[!A-Za-z0-9._-]*|*..*)
            die "Invalid --version value: $VERSION"
            ;;
        v[0-9]*)
            ;;
        [0-9]*)
            VERSION="v${VERSION}"
            ;;
        *)
            die "Invalid --version value: $VERSION (expected e.g. v0.9.0)"
            ;;
    esac
fi

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
    Darwin)
        case "$ARCH" in
            arm64|aarch64) TARGET="aarch64-apple-darwin" ;;
            x86_64|amd64)  TARGET="x86_64-apple-darwin" ;;
            *) die "Unsupported macOS architecture: $ARCH" ;;
        esac
        ;;
    Linux)
        case "$ARCH" in
            x86_64|amd64)  TARGET="x86_64-unknown-linux-gnu" ;;
            aarch64|arm64) TARGET="aarch64-unknown-linux-gnu" ;;
            *) die "Unsupported Linux architecture: $ARCH" ;;
        esac
        ;;
    *)
        die "Unsupported operating system: $OS (Windows builds are published as .zip archives on GitHub Releases: https://github.com/${REPO}/releases)"
        ;;
esac

ARCHIVE="review-desk-cli-${TARGET}.tar.gz"
if [ -n "$VERSION" ]; then
    BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"
else
    BASE_URL="https://github.com/${REPO}/releases/latest/download"
fi
ARCHIVE_URL="${BASE_URL}/${ARCHIVE}"
CHECKSUMS_URL="${BASE_URL}/SHA256SUMS.txt"

if [ -z "$INSTALL_DIR" ]; then
    if [ -d "/usr/local/bin" ] && [ -w "/usr/local/bin" ]; then
        INSTALL_DIR="/usr/local/bin"
    else
        [ -n "${HOME:-}" ] || die "HOME is not set; pass --install-dir or set REVIEW_DESK_INSTALL_DIR"
        INSTALL_DIR="${HOME}/.local/bin"
    fi
fi

if [ "$DRY_RUN" -eq 1 ]; then
    printf 'review-desk installer (dry run)\n'
    printf '  os:           %s\n' "$OS"
    printf '  arch:         %s\n' "$ARCH"
    printf '  target:       %s\n' "$TARGET"
    printf '  version:      %s\n' "${VERSION:-latest}"
    printf '  archive_url:  %s\n' "$ARCHIVE_URL"
    printf '  checksums:    %s\n' "$CHECKSUMS_URL"
    printf '  install_dir:  %s\n' "$INSTALL_DIR"
    printf '  binary:       %s/review-desk\n' "$INSTALL_DIR"
    exit 0
fi

download() {
    url="$1"
    dest="$2"
    case "$url" in
        https://*) ;;
        *) die "Refusing non-HTTPS download URL: $url" ;;
    esac
    if command -v curl >/dev/null 2>&1; then
        curl --proto '=https' --tlsv1.2 -fsSL -o "$dest" "$url" \
            || die "Failed to download $url"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$dest" "$url" \
            || die "Failed to download $url"
    else
        die "Neither curl nor wget is installed; install one and try again"
    fi
}

sha256_file() {
    file="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{ print tolower($1) }'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$file" | awk '{ print tolower($1) }'
    elif command -v openssl >/dev/null 2>&1; then
        openssl dgst -sha256 "$file" | awk '{ print tolower($NF) }'
    else
        die "Cannot verify SHA-256 checksum: install sha256sum, shasum, or openssl"
    fi
}

command -v tar >/dev/null 2>&1 || die "tar is required to extract the release archive"

tmp_base="${TMPDIR:-/tmp}"
tmp_base="${tmp_base%/}"
TMP_DIR="$(mktemp -d "${tmp_base}/review-desk-install.XXXXXX")"

printf 'Downloading %s...\n' "$ARCHIVE"
download "$ARCHIVE_URL" "${TMP_DIR}/${ARCHIVE}"
download "$CHECKSUMS_URL" "${TMP_DIR}/SHA256SUMS.txt"

EXPECTED_SHA="$(
    awk -v file="$ARCHIVE" '
        NF >= 2 {
            name = $2
            sub(/^\*/, "", name)
            if (name == file) {
                print tolower($1)
            }
        }
    ' "${TMP_DIR}/SHA256SUMS.txt"
)"

[ -n "$EXPECTED_SHA" ] || die "SHA256SUMS.txt does not contain an entry for ${ARCHIVE}"
LINE_COUNT="$(printf '%s\n' "$EXPECTED_SHA" | wc -l | tr -d '[:space:]')"
[ "$LINE_COUNT" = "1" ] || die "SHA256SUMS.txt contains multiple entries for ${ARCHIVE}"
printf '%s\n' "$EXPECTED_SHA" | grep -Eq '^[0-9a-f]{64}$' \
    || die "Malformed SHA-256 entry for ${ARCHIVE} in SHA256SUMS.txt"

ACTUAL_SHA="$(sha256_file "${TMP_DIR}/${ARCHIVE}")"
printf '%s\n' "$ACTUAL_SHA" | grep -Eq '^[0-9a-f]{64}$' \
    || die "Failed to compute SHA-256 digest for ${ARCHIVE}"

if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
    die "SHA-256 checksum mismatch for ${ARCHIVE} (expected ${EXPECTED_SHA}, got ${ACTUAL_SHA}); aborting without extracting"
fi

printf 'Verified SHA-256 checksum (%s).\n' "$ACTUAL_SHA"

mkdir -p "${TMP_DIR}/extract"
tar -xzf "${TMP_DIR}/${ARCHIVE}" -C "${TMP_DIR}/extract"
[ -f "${TMP_DIR}/extract/review-desk" ] || die "Archive ${ARCHIVE} did not contain review-desk binary"

mkdir -p "$INSTALL_DIR"
STAGED_BIN="${INSTALL_DIR}/.review-desk.install.$$"
cp "${TMP_DIR}/extract/review-desk" "$STAGED_BIN"
chmod 755 "$STAGED_BIN"
mv -f "$STAGED_BIN" "${INSTALL_DIR}/review-desk"
STAGED_BIN=""

VERSION_OUT="$("${INSTALL_DIR}/review-desk" --version)"
printf 'Installed %s to %s/review-desk\n' "$VERSION_OUT" "$INSTALL_DIR"

case ":${PATH:-}:" in
    *":${INSTALL_DIR}:"*)
        ;;
    *)
        printf '\nAdd %s to your PATH to run review-desk from anywhere:\n' "$INSTALL_DIR"
        printf '  export PATH="%s:$PATH"\n' "$INSTALL_DIR"
        ;;
esac

printf '\nNext step: run `review-desk init` inside any Git repository to wire up your coding agents.\n'
