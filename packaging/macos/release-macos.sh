#!/usr/bin/env bash
# mdtools release build on macOS: the mdtools .pkg (both programs), mdpad.dmg
# and the mdperfect .tar.gz,
# universal binaries (Apple silicon and Intel).
#
# Run it on the Mac, from any folder:
#     bash packaging/macos/release-macos.sh [--skip-tests] [--allow-dirty]
#
# Output, in dist/<version>/ of the project (on the share, so the Windows
# PC sees the files at once):
#     mdtools-<version>-macos-universal.pkg     (both programs, with choices)
#     mdpad-<version>-macos-universal.dmg       (mdpad only, drag to Applications)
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

# The stage is in a local folder, not on the network share: on the share
# all files have the mode rwx------, and the .pkg then installs an app
# that only root can read ("damaged or incomplete"). umask and chmod give
# the normal modes (755 programs and folders, 644 other files).
umask 022
rm -rf "$DIST/stage-macos"
STAGEBASE="$(mktemp -d "${TMPDIR:-/tmp}/mdtools-stage.XXXXXX")"
STAGE="$STAGEBASE/stage-macos"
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
step "file modes" chmod -R u+rwX,go+rX,go-w "$STAGE"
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

# ------------------------------------------------------------------ mdtools.pkg
# One installer for both programs, as on Windows: a choice for mdpad
# (/Applications) and one for mdperfect (/usr/local/bin), both on by
# default, plus the uninstall script (always). pkgbuild and productbuild
# cannot write on the network share ("Cannot open BOM"): build in a local
# folder, then copy the result.
PKG="$DIST/mdtools-$VERSION-macos-universal.pkg"
rm -f "$PKG" "$DIST/mdperfect-$VERSION-macos-universal.pkg"
PKGTMP="$(mktemp -d "${TMPDIR:-/tmp}/mdtools-pkg.XXXXXX")"

# mdpad: the app bundle, not relocatable (always to /Applications)
mkdir -p "$PKGTMP/padroot"
step "copy mdpad.app" ditto "$APP" "$PKGTMP/padroot/mdpad.app"
chmod -R u+rwX,go+rX,go-w "$PKGTMP/padroot"
step "mdpad component plist" pkgbuild --analyze --root "$PKGTMP/padroot" "$PKGTMP/mdpad.plist"
step "mdpad not relocatable" plutil -replace 0.BundleIsRelocatable -bool NO "$PKGTMP/mdpad.plist"
step "mdpad component" pkgbuild --root "$PKGTMP/padroot" --component-plist "$PKGTMP/mdpad.plist" \
    --identifier ai.idadox.mdpad --version "$VERSION" --install-location /Applications \
    "$PKGTMP/mdpad.pkg"

# mdperfect: the binary and its licenses
mkdir -p "$PKGTMP/perfectroot/usr/local/bin" "$PKGTMP/perfectroot/usr/local/share/doc/mdperfect"
cp "$STAGE/mdperfect" "$PKGTMP/perfectroot/usr/local/bin/"
cp "$STAGE/LICENSE.txt" "$STAGE/THIRD-PARTY-LICENSES.txt" "$PKGTMP/perfectroot/usr/local/share/doc/mdperfect/"
chmod -R u+rwX,go+rX,go-w "$PKGTMP/perfectroot"
step "mdperfect component" pkgbuild --root "$PKGTMP/perfectroot" \
    --identifier ai.idadox.mdperfect --version "$VERSION" --install-location / \
    "$PKGTMP/mdperfect.pkg"

# the uninstall script, always installed
mkdir -p "$PKGTMP/commonroot/usr/local/share/mdtools"
cp packaging/macos/uninstall.sh "$PKGTMP/commonroot/usr/local/share/mdtools/uninstall.sh"
chmod 755 "$PKGTMP/commonroot/usr/local/share/mdtools/uninstall.sh"
step "uninstall component" pkgbuild --root "$PKGTMP/commonroot" \
    --identifier ai.idadox.mdtools --version "$VERSION" --install-location / \
    "$PKGTMP/mdtools-common.pkg"

cat > "$PKGTMP/distribution.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
    <title>mdtools $VERSION</title>
    <organization>ai.idadox</organization>
    <domains enable_localSystem="true"/>
    <options customize="allow" require-scripts="false" hostArchitectures="arm64,x86_64"/>
    <allowed-os-versions><os-version min="11.0"/></allowed-os-versions>
    <choices-outline>
        <line choice="mdpad"/>
        <line choice="mdperfect"/>
        <line choice="common"/>
    </choices-outline>
    <choice id="mdpad" title="mdpad"
        description="The Markdown editor with windows and menus. It goes to the Applications folder.">
        <pkg-ref id="ai.idadox.mdpad"/>
    </choice>
    <choice id="mdperfect" title="mdperfect"
        description="The Markdown editor for the terminal. It goes to /usr/local/bin, so the command mdperfect works in Terminal.">
        <pkg-ref id="ai.idadox.mdperfect"/>
    </choice>
    <choice id="common" title="Uninstall script" visible="false" enabled="false" selected="true">
        <pkg-ref id="ai.idadox.mdtools"/>
    </choice>
    <pkg-ref id="ai.idadox.mdpad" version="$VERSION" onConclusion="none">mdpad.pkg</pkg-ref>
    <pkg-ref id="ai.idadox.mdperfect" version="$VERSION" onConclusion="none">mdperfect.pkg</pkg-ref>
    <pkg-ref id="ai.idadox.mdtools" version="$VERSION" onConclusion="none">mdtools-common.pkg</pkg-ref>
</installer-gui-script>
EOF
step "mdtools .pkg" productbuild --distribution "$PKGTMP/distribution.xml" \
    --package-path "$PKGTMP" "$PKGTMP/mdtools.pkg"

# every file in the package: owner root, readable by all users
check_modes() {
    pkgutil --expand "$1" "$PKGTMP/expanded" || return 1
    local bad
    bad="$(for bom in "$PKGTMP"/expanded/*.pkg/Bom; do lsbom -p fMU "$bom"; done |
        awk -F'\t' 'substr($2, 8, 1) != "r" || $3 != "root"')"
    if [ -n "$bad" ]; then
        echo "These files are not owned by root, or other users cannot read them:"
        echo "$bad"
        return 1
    fi
    for bom in "$PKGTMP"/expanded/*.pkg/Bom; do lsbom -p fMU "$bom"; done | grep -E 'MacOS/mdpad|bin/mdperfect|uninstall.sh'
}
step "check the package file modes" check_modes "$PKGTMP/mdtools.pkg"
step "copy the .pkg" cp "$PKGTMP/mdtools.pkg" "$PKG"
rm -rf "$PKGTMP" "$STAGEBASE"

# ------------------------------------------------------------------ summary
echo
echo "==== Files"
ls -l "$DMG" "$PKG" "$TGZ"
echo
echo "Done. The files are in $DIST (the Windows PC sees them on the share)."
echo "Log: $LOG"
