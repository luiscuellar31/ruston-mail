#!/usr/bin/env bash
# ==============================================================================
# Ruston Mail - macOS Application & DMG Packaging Script
# Builds Ruston Mail.app with ruston-cli inside it, signs both ad-hoc (or with
# Developer ID), and creates a drag-and-drop installer disk image (.dmg).
# ==============================================================================

set -euo pipefail

log()  { printf "\033[1;34m[INFO]\033[0m %s\n" "$*"; }
die()  { printf "\033[1;31m[FAIL]\033[0m %s\n" "$*" >&2; exit 1; }

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
ASSETS_DIR="$REPO_ROOT/assets/macos"
DIST_DIR="$REPO_ROOT/dist"

APP_NAME="Ruston Mail"
EXECUTABLE="ruston"
CLI_EXECUTABLE="ruston-cli"
IDENTIFIER="com.luiscuellar.ruston-mail"

usage() {
    cat << EOF
Usage: $(basename "$0") [OPTIONS]

Packages Ruston Mail as a native macOS application bundle and draggable DMG.
The bundle carries ruston-cli in Contents/MacOS next to the app.

Options:
  --skip-build          Skip cargo build --release and package existing binaries
  --target <TRIPLE>     Specify target architecture triple (e.g. aarch64-apple-darwin)
  --binary <PATH>       Path to a pre-built ruston executable; ruston-cli is
                        taken from the same directory (implies --skip-build)
  --dist <PATH>         Custom output directory (default: dist/)
  -h, --help            Show this help message

Environment variables:
  CODESIGN_IDENTITY     Signing identity (default: "-" for ad-hoc signing; the
                        DMG name then ends in -UNSIGNED)
  MACOSX_DEPLOYMENT_TARGET
                        Oldest macOS the build supports (default: the
                        LSMinimumSystemVersion in assets/macos/Info.plist)
EOF
    exit 0
}

SKIP_BUILD=0
TARGET_TRIPLE=""
CUSTOM_BINARY=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --target)
            (($# >= 2)) || die "Missing value for $1"
            TARGET_TRIPLE="$2"
            shift 2
            ;;
        --binary)
            (($# >= 2)) || die "Missing value for $1"
            CUSTOM_BINARY="$2"
            shift 2
            ;;
        --dist)
            (($# >= 2)) || die "Missing value for $1"
            DIST_DIR="$2"
            shift 2
            ;;
        -h|--help)
            usage
            ;;
        *)
            die "Unknown option: $1"
            ;;
    esac
done

for cmd in codesign hdiutil sips; do
    command -v "$cmd" >/dev/null 2>&1 || die "Missing required command: $cmd"
done

VERSION="$("$REPO_ROOT/packaging/workspace-version.sh")"
BUILD="${VERSION%%-*}"
ARCH="$(uname -m)"
[[ -n "$TARGET_TRIPLE" ]] && ARCH="${TARGET_TRIPLE%%-*}"
# macOS names the Apple Silicon architecture arm64.
[[ "$ARCH" == "aarch64" ]] && ARCH="arm64"

# Build for the oldest macOS the bundle declares, so every binary agrees with it.
MINIMUM_MACOS="$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$ASSETS_DIR/Info.plist")"
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-$MINIMUM_MACOS}"

log "Packaging $APP_NAME v$VERSION ($ARCH, macOS $MACOSX_DEPLOYMENT_TARGET or later)"

# 1. Build release binaries, unless they are given or the build is skipped
RELEASE_DIR="$REPO_ROOT/target/${TARGET_TRIPLE:+$TARGET_TRIPLE/}release"
BINARY_PATH="${CUSTOM_BINARY:-$RELEASE_DIR/$EXECUTABLE}"
if [[ -z "$CUSTOM_BINARY" && "$SKIP_BUILD" -eq 0 ]]; then
    log "Building release binaries ($EXECUTABLE, $CLI_EXECUTABLE)..."
    # --locked builds the audited dependency versions from Cargo.lock.
    BUILD_ARGS=(--locked --release -p ruston-mail -p ruston-cli --bins)
    if [[ -n "$TARGET_TRIPLE" ]]; then
        BUILD_ARGS+=(--target "$TARGET_TRIPLE")
    fi
    (cd "$REPO_ROOT" && cargo build "${BUILD_ARGS[@]}")
fi
CLI_PATH="$(dirname "$BINARY_PATH")/$CLI_EXECUTABLE"

[[ -f "$BINARY_PATH" ]] || die "Binary not found at: $BINARY_PATH"
[[ -f "$CLI_PATH" ]] || die "CLI binary not found at: $CLI_PATH"

mkdir -p "$DIST_DIR"

# 2. Ensure icon exists
ICNS_PATH="$ASSETS_DIR/ruston-mail.icns"
if [[ ! -f "$ICNS_PATH" ]]; then
    PNG_SOURCE="$ASSETS_DIR/ruston-mail-1024.png"
    [[ -f "$PNG_SOURCE" ]] \
        || die "Neither 'ruston-mail.icns' nor 'ruston-mail-1024.png' was found in $ASSETS_DIR"

    log "Generating .icns from $(basename "$PNG_SOURCE")..."
    iconset_temp="$(mktemp -d)"
    iconset="$iconset_temp/ruston-mail.iconset"
    mkdir -p "$iconset"
    for size in 16 32 128 256 512; do
        sips -z "$size" "$size" "$PNG_SOURCE" --out "$iconset/icon_${size}x${size}.png" >/dev/null
        double=$((size * 2))
        sips -z "$double" "$double" "$PNG_SOURCE" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$iconset" -o "$ICNS_PATH"
    rm -rf "$iconset_temp"
fi

# 3. Assemble .app bundle
APP_DIR="$DIST_DIR/$APP_NAME.app"
log "Assembling bundle at: $APP_DIR"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$BINARY_PATH" "$APP_DIR/Contents/MacOS/$EXECUTABLE"
cp "$CLI_PATH" "$APP_DIR/Contents/MacOS/$CLI_EXECUTABLE"
chmod 755 "$APP_DIR/Contents/MacOS/$EXECUTABLE" "$APP_DIR/Contents/MacOS/$CLI_EXECUTABLE"

cp "$ICNS_PATH" "$APP_DIR/Contents/Resources/ruston-mail.icns"

# The licenses: Ruston Mail's and those of what it ships with it. Settings
# finds the notices here (src/licenses.rs), so keep the two in step.
cp "$REPO_ROOT/LICENSE" "$REPO_ROOT/THIRD_PARTY_NOTICES.txt" "$APP_DIR/Contents/Resources/"

PLIST_TEMPLATE="$ASSETS_DIR/Info.plist"
[[ -f "$PLIST_TEMPLATE" ]] || die "Info.plist template missing at: $PLIST_TEMPLATE"
sed \
    -e "s/__VERSION__/$VERSION/g" \
    -e "s/__BUILD__/$BUILD/g" \
    -e "s/__IDENTIFIER__/$IDENTIFIER/g" \
    -e "s/__EXECUTABLE__/$EXECUTABLE/g" \
    "$PLIST_TEMPLATE" > "$APP_DIR/Contents/Info.plist"

# 4. Code signing (Ad-hoc by default, or with Developer ID if configured)
ENTITLEMENTS="$ASSETS_DIR/entitlements.plist"
# The hardened runtime refuses injected libraries (DYLD_INSERT_LIBRARIES) in a
# process that can read the session from the keychain. The binary links only
# system frameworks, so library validation has nothing else to refuse.
SIGN_ARGS=(--force --options runtime)

if [[ -n "${CODESIGN_IDENTITY:-}" ]]; then
    log "Signing bundle with Developer ID: $CODESIGN_IDENTITY"
    SIGN_ARGS+=(--timestamp --sign "$CODESIGN_IDENTITY")
    DMG_SUFFIX=""
else
    # Each ad-hoc build is a different app to Gatekeeper and the keychain.
    log "Signing bundle with an ad-hoc identity (not notarized)"
    SIGN_ARGS+=(-s - --timestamp=none)
    DMG_SUFFIX="-UNSIGNED"
fi

if [[ -f "$ENTITLEMENTS" ]]; then
    SIGN_ARGS+=(--entitlements "$ENTITLEMENTS")
fi

# Nested code is signed before the bundle that seals it.
codesign "${SIGN_ARGS[@]}" --identifier "$IDENTIFIER.cli" \
    "$APP_DIR/Contents/MacOS/$CLI_EXECUTABLE"
codesign "${SIGN_ARGS[@]}" "$APP_DIR"
log "Verifying code signature..."
codesign --verify --deep --strict --verbose=2 "$APP_DIR"

# 5. Create drag-and-drop DMG
DMG_NAME="ruston-mail-${VERSION}-${ARCH}${DMG_SUFFIX}.dmg"
DMG_PATH="$DIST_DIR/$DMG_NAME"
log "Creating disk image ($DMG_NAME)..."

STAGING="$(mktemp -d -t ruston-mail-dmg)"
trap 'rm -rf "$STAGING"' EXIT

cp -R "$APP_DIR" "$STAGING/"
ln -s /Applications "$STAGING/Applications"

if [[ -f "$ASSETS_DIR/dmg-readme.txt" ]]; then
    cp "$ASSETS_DIR/dmg-readme.txt" "$STAGING/README.txt"
fi

rm -f "$DMG_PATH"

# On a busy machine, as a CI runner can be, hdiutil sometimes finds the
# folder it reads still in use and fails with "Resource busy"; the same call
# passes a moment later. Any other failure stops the packaging at once.
attempt=1
until said="$(hdiutil create -ov -fs HFS+ -volname "$APP_NAME" \
    -srcfolder "$STAGING" \
    -format UDZO \
    -imagekey zlib-level=9 \
    "$DMG_PATH" 2>&1 >/dev/null)"; do
    if [[ "$said" != *"Resource busy"* ]] || ((attempt == 3)); then
        die "hdiutil could not create the DMG: $said"
    fi
    log "hdiutil found the resource busy; trying again in 5 seconds..."
    attempt=$((attempt + 1))
    sleep 5
done
if [[ -n "$said" ]]; then
    printf '%s\n' "$said" >&2
fi

log "Verifying DMG integrity..."
hdiutil verify "$DMG_PATH" >/dev/null

# 6. Generate SHA-256 checksum
SHA_FILE="${DMG_PATH}.sha256"
shasum -a 256 "$DMG_PATH" | awk '{print $1}' > "$SHA_FILE"
SHA_VAL="$(cat "$SHA_FILE")"

log "========================================================"
log "Successfully packaged $APP_NAME!"
log "  Bundle:   $APP_DIR"
log "  DMG:      $DMG_PATH"
log "  SHA-256:  $SHA_VAL"
log "========================================================"
