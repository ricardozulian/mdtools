#!/usr/bin/env bash
# mdtools release build on macOS: mdpad.dmg and mdperfect (.pkg, .tar.gz),
# universal binaries (Apple silicon and Intel).
#
# Run it on the Mac, from any folder:
#     bash packaging/macos/release-macos.sh [--skip-tests] [--allow-dirty]
#
# Output, in dist/<version>/ of the project (on the share, so the Windows
# PC sees the files at once):
#     mdpad-<version>-macos-universal.dmg
#     mdperfect-<version>-macos-universal.pkg
#     mdperfect-<version>-macos-universal.tar.gz
#     release-macos-<time>.log
#
# Needs: Xcode command line tools, rustup, python3. The script adds the
# Rust targets aarch64-apple-darwin and x86_64-apple-darwin if they are
# missing (one download, the first time only).
# No Apple signing or notarization yet (see ROADMAP.md): ad-hoc signatures.
# bash 3.2 (the macOS bash) is enough.

set -u
SKIP_TESTS=0
ALLOW_DIRTY=0
for arg in "$@"; do
    case "$arg" in
        --skip-tests) SKIP_TESTS=1 ;;
        --allow-dirty) ALLOW_DIRTY=1 ;;
        *) echo "unknown option: $arg"; exit 2 ;;
    esac
done

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT" || exit 1
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/mdtools-target}"
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
TARGETS="aarch64-apple-darwin x86_64-apple-darwin"

VERSION="$(cargo metadata --format-version 1 --no-deps --locked |
    python3 -c 'import json,sys; print([p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="mdpad"][0])')"
[ -n "$VERSION" ] || { echo "ERROR: cannot read the version"; exit 1; }
DIST="$ROOT/dist/$VERSION"
mkdir -p "$DIST"
STAMP="$(date +%Y%m%d-%H%M%S)"
LOG="$DIST/release-macos-$STAMP.log"
exec > >(tee -a "$LOG") 2>&1

stop() {
    echo
    echo "STOPPED: $1"
    echo "Log: $LOG"
    exit 1
}

step() {
    local title="$1"
    shift
    echo
    echo "---- $title"
    "$@" || stop "$title failed"
}

echo "mdtools $VERSION release build for macOS, $STAMP"
echo "project: $ROOT"
echo "output:  $DIST"
echo "target:  $CARGO_TARGET_DIR"

# ------------------------------------------------------------------ checks
# The project is on the Windows share: the files have CRLF line ends and
# no mode bits. Compare as the Windows git does, else all files look changed.
GIT=(git -c safe.directory="$ROOT" -c core.autocrlf=true -c core.fileMode=false)
if [ "$ALLOW_DIRTY" = 0 ] && [ -n "$("${GIT[@]}" status --porcelain)" ]; then
    "${GIT[@]}" status --short
    stop "uncommitted changes (use --allow-dirty for a test build)"
fi
"${GIT[@]}" log -1 --format='%h %ad %s' --date=iso
rustc --version
# the two Rust targets of a universal binary; the first run adds them
for t in $TARGETS; do
    if ! rustup target list --installed | grep -qx "$t"; then
        step "rustup target add $t" rustup target add "$t"
    fi
done

# ------------------------------------------------------------------ build
[ "$SKIP_TESTS" = 1 ] || step "cargo test" cargo test --locked --workspace
for t in $TARGETS; do
    step "cargo build mdpad ($t)" cargo build --locked --profile release-gui -p mdpad --target "$t"
    step "cargo build mdperfect ($t)" cargo build --locked --release -p mdperfect --target "$t"
done

STAGE="$DIST/stage-macos"
rm -rf "$STAGE"
mkdir -p "$STAGE"
step "lipo mdpad" lipo -create -output "$STAGE/mdpad" \
    "$CARGO_TARGET_DIR/aarch64-apple-darwin/release-gui/mdpad" \
    "$CARGO_TARGET_DIR/x86_64-apple-darwin/release-gui/mdpad"
step "lipo mdperfect" lipo -create -output "$STAGE/mdperfect" \
    "$CARGO_TARGET_DIR/aarch64-apple-darwin/release/mdperfect" \
    "$CARGO_TARGET_DIR/x86_64-apple-darwin/release/mdperfect"
lipo -info "$STAGE/mdpad" "$STAGE/mdperfect"

step "license list" python3 -I packaging/licenses.py \
    --target aarch64-apple-darwin --target x86_64-apple-darwin \
    --out "$STAGE/THIRD-PARTY-LICENSES.txt"
cp LICENSE "$STAGE/LICENSE.txt"

# ------------------------------------------------------------------ mdpad.app
APP="$STAGE/dmg/mdpad.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$STAGE/mdpad" "$APP/Contents/MacOS/mdpad"
sed "s/VERSION/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
ICONSET="$STAGE/mdpad.iconset"
mkdir -p "$ICONSET"
for s in 16 32 64 128 256; do
    sips -z $s $s assets/mdpad.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
done
for s in 16 32 64 128; do
    sips -z $((s * 2)) $((s * 2)) assets/mdpad.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
step "app icon" iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/mdpad.icns"
cp "$STAGE/LICENSE.txt" "$STAGE/THIRD-PARTY-LICENSES.txt" "$APP/Contents/Resources/"
# ad-hoc signature (Apple silicon needs one); no Developer ID yet
step "sign mdpad.app (ad-hoc)" codesign --force --deep -s - "$APP"

# the disk image: the app, a link to Applications, the licenses, the steps
ln -s /Applications "$STAGE/dmg/Applications"
cp "$STAGE/LICENSE.txt" "$STAGE/THIRD-PARTY-LICENSES.txt" "$STAGE/dmg/"
cp packaging/macos/first-start.txt "$STAGE/dmg/Read me first.txt"
DMG="$DIST/mdpad-$VERSION-macos-universal.dmg"
rm -f "$DMG"
step "disk image" hdiutil create -volname "mdpad $VERSION" -srcfolder "$STAGE/dmg" \
    -ov -format UDZO "$DMG"

# ------------------------------------------------------------------ mdperfect
step "sign mdperfect (ad-hoc)" codesign --force -s - "$STAGE/mdperfect"
TARDIR="$STAGE/tar/mdperfect-$VERSION"
mkdir -p "$TARDIR"
cp "$STAGE/mdperfect" "$STAGE/LICENSE.txt" "$STAGE/THIRD-PARTY-LICENSES.txt" "$TARDIR/"
cp packaging/macos/mdperfect-install.txt "$TARDIR/INSTALL.txt"
TGZ="$DIST/mdperfect-$VERSION-macos-universal.tar.gz"
step "mdperfect tar.gz" tar -czf "$TGZ" -C "$STAGE/tar" "mdperfect-$VERSION"

PKGROOT="$STAGE/pkgroot"
mkdir -p "$PKGROOT/usr/local/bin" "$PKGROOT/usr/local/share/doc/mdperfect"
cp "$STAGE/mdperfect" "$PKGROOT/usr/local/bin/"
cp "$STAGE/LICENSE.txt" "$STAGE/THIRD-PARTY-LICENSES.txt" "$PKGROOT/usr/local/share/doc/mdperfect/"
PKG="$DIST/mdperfect-$VERSION-macos-universal.pkg"
rm -f "$PKG"
# pkgbuild cannot write on the network share ("Cannot open BOM"): make
# the package in a local folder, then copy it
PKGTMP="$(mktemp -d "${TMPDIR:-/tmp}/mdtools-pkg.XXXXXX")"
step "mdperfect .pkg" pkgbuild --root "$PKGROOT" --identifier ai.idadox.mdperfect \
    --version "$VERSION" --install-location / "$PKGTMP/mdperfect.pkg"
step "copy the .pkg" cp "$PKGTMP/mdperfect.pkg" "$PKG"
rm -rf "$PKGTMP"

# ------------------------------------------------------------------ summary
echo
echo "==== Files"
ls -l "$DMG" "$PKG" "$TGZ"
echo
echo "Done. The files are in $DIST (the Windows PC sees them on the share)."
echo "Log: $LOG"
