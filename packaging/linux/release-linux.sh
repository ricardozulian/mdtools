#!/usr/bin/env bash
# mdtools release build for Linux. Runs in the build container
# (packaging/linux/Dockerfile, Ubuntu 22.04); release-linux.ps1 starts it.
#
#     bash packaging/linux/release-linux.sh [--skip-tests] [--allow-dirty]
#
# Output, in dist/<version>/ of the project:
#     mdpad-<v>-linux-x86_64.AppImage
#     mdpad-<v>-linux-x86_64.tar.gz      mdperfect-<v>-linux-x86_64.tar.gz
#     mdpad_<v>-1_amd64.deb              mdperfect_<v>-1_amd64.deb
#     mdpad-<v>-1.x86_64.rpm             mdperfect-<v>-1.x86_64.rpm
#     release-linux-<time>.log
# The Arch packages come from packaging/linux/arch/release-arch.sh (on an
# Arch system, from the two tar.gz files).
#
# mdpad links to glibc 2.35 or later (the GUI libraries load at run time);
# mdperfect is a static musl binary.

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
MAINTAINER="${MDTOOLS_MAINTAINER:-Ricardo Amaral <releases@humans.idadox.ai>}"
HOMEPAGE="https://idadox.ai"
REL=1
MUSL=x86_64-unknown-linux-musl
T="${CARGO_TARGET_DIR:-$ROOT/target}"
# the working tree comes from Windows (CRLF, no file modes): ignore those
GIT=(git -c safe.directory="$ROOT" -c core.autocrlf=true -c core.fileMode=false)

VERSION="$(cargo metadata --format-version 1 --no-deps --locked |
    python3 -c 'import json,sys; print([p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="mdpad"][0])')"
[ -n "$VERSION" ] || { echo "ERROR: cannot read the version"; exit 1; }
DIST="$ROOT/dist/$VERSION"
mkdir -p "$DIST"
STAMP="$(date +%Y%m%d-%H%M%S)"
LOG="$DIST/release-linux-$STAMP.log"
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

echo "mdtools $VERSION release build for Linux, $STAMP"
echo "project: $ROOT"
echo "output:  $DIST"
echo "target:  $T"
grep PRETTY_NAME /etc/os-release
ldd --version | head -1

# ------------------------------------------------------------------ checks
if [ "$ALLOW_DIRTY" = 0 ] && [ -n "$("${GIT[@]}" status --porcelain)" ]; then
    "${GIT[@]}" status --short
    stop "uncommitted changes (use --allow-dirty for a test build)"
fi
"${GIT[@]}" log -1 --format='%h %ad %s' --date=iso
rustc --version

# ------------------------------------------------------------------ build
[ "$SKIP_TESTS" = 1 ] || step "cargo test" cargo test --locked --workspace
step "cargo build mdpad (release-gui)" cargo build --locked --profile release-gui -p mdpad
step "cargo build mdperfect (static, musl)" cargo build --locked --release -p mdperfect --target "$MUSL"
PAD="$T/release-gui/mdpad"
PERFECT="$T/$MUSL/release/mdperfect"
file "$PAD" "$PERFECT"
file "$PERFECT" | grep -q "static" || stop "mdperfect is not a static binary"

# the package dependencies below assume these libraries only
echo
echo "---- libraries of mdpad"
readelf -d "$PAD" | grep NEEDED
for lib in $(readelf -d "$PAD" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p'); do
    case "$lib" in
        libc.so.6 | libm.so.6 | libgcc_s.so.1 | libpthread.so.0 | libdl.so.2 | librt.so.1 | ld-linux-x86-64.so.2) ;;
        *) stop "mdpad needs $lib: add it to the package dependencies" ;;
    esac
done
echo "newest glibc symbol: $(objdump -T "$PAD" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)"

STAGE="$DIST/stage-linux"
rm -rf "$STAGE"
mkdir -p "$STAGE"
step "license list" python3 -I packaging/licenses.py \
    --target x86_64-unknown-linux-gnu --target "$MUSL" \
    --out "$STAGE/THIRD-PARTY-LICENSES.txt"
cp LICENSE "$STAGE/LICENSE"

# ------------------------------------------------------------------ install trees
# one tree for each program, used by the .deb, the .rpm and the AppImage
tree_mdpad() {
    local r="$1"
    install -Dm755 "$PAD" "$r/usr/bin/mdpad"
    install -Dm644 packaging/linux/mdpad.desktop "$r/usr/share/applications/mdpad.desktop"
    install -Dm644 assets/mdpad.png "$r/usr/share/icons/hicolor/256x256/apps/mdpad.png"
    install -Dm644 "$STAGE/LICENSE" "$r/usr/share/doc/mdpad/copyright"
    install -Dm644 "$STAGE/THIRD-PARTY-LICENSES.txt" "$r/usr/share/doc/mdpad/THIRD-PARTY-LICENSES.txt"
}
tree_mdperfect() {
    local r="$1"
    install -Dm755 "$PERFECT" "$r/usr/bin/mdperfect"
    install -Dm644 "$STAGE/LICENSE" "$r/usr/share/doc/mdperfect/copyright"
    install -Dm644 "$STAGE/THIRD-PARTY-LICENSES.txt" "$r/usr/share/doc/mdperfect/THIRD-PARTY-LICENSES.txt"
}
step "desktop file" desktop-file-validate packaging/linux/mdpad.desktop

# ------------------------------------------------------------------ tar.gz
for p in mdpad mdperfect; do
    d="$STAGE/tar/$p-$VERSION"
    mkdir -p "$d"
    if [ "$p" = mdpad ]; then
        cp "$PAD" packaging/linux/mdpad.desktop assets/mdpad.png "$d/"
    else
        cp "$PERFECT" "$d/"
    fi
    cp "$STAGE/LICENSE" "$STAGE/THIRD-PARTY-LICENSES.txt" "$d/"
    cp "packaging/linux/install-$p.txt" "$d/INSTALL.txt"
    step "$p tar.gz" tar --owner=0 --group=0 --numeric-owner -czf \
        "$DIST/$p-$VERSION-linux-x86_64.tar.gz" -C "$STAGE/tar" "$p-$VERSION"
done

# ------------------------------------------------------------------ AppImage
APPDIR="$STAGE/AppDir"
tree_mdpad "$APPDIR"
cp packaging/linux/mdpad.desktop "$APPDIR/mdpad.desktop"
cp assets/mdpad.png "$APPDIR/mdpad.png"
ln -s mdpad.png "$APPDIR/.DirIcon"
ln -s usr/bin/mdpad "$APPDIR/AppRun"
APPIMAGE_OUT="$DIST/mdpad-$VERSION-linux-x86_64.AppImage"
rm -f "$APPIMAGE_OUT"
step "AppImage" env ARCH=x86_64 appimagetool --no-appstream \
    --runtime-file /opt/appimage-runtime-x86_64 "$APPDIR" "$APPIMAGE_OUT"

# ------------------------------------------------------------------ .deb
deb() {
    local p="$1" depends="$2" recommends="$3" summary="$4" text="$5"
    local r="$STAGE/deb-$p"
    "tree_$p" "$r"
    mkdir -p "$r/DEBIAN"
    {
        echo "Package: $p"
        echo "Version: $VERSION-$REL"
        echo "Architecture: amd64"
        echo "Maintainer: $MAINTAINER"
        echo "Installed-Size: $(du -sk "$r/usr" | cut -f1)"
        [ -n "$depends" ] && echo "Depends: $depends"
        [ -n "$recommends" ] && echo "Recommends: $recommends"
        echo "Section: editors"
        echo "Priority: optional"
        echo "Homepage: $HOMEPAGE"
        echo "Description: $summary"
        echo "$text" | fold -s -w 72 | sed 's/^/ /'
    } > "$r/DEBIAN/control"
    cat "$r/DEBIAN/control"
    step "$p .deb" dpkg-deb --root-owner-group -Zxz --build "$r" "$DIST/${p}_$VERSION-${REL}_amd64.deb"
}
deb mdpad "libc6 (>= 2.35), libgcc-s1" \
    "libegl1, libgl1, libxkbcommon0, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, xdg-desktop-portal, xdg-desktop-portal-backend | zenity" \
    "Markdown editor with a WYSIWYG view" \
    "mdpad edits Markdown in two views: the Markdown text with colors, and a formatted (WYSIWYG) view. Both views edit. It copies clean text and HTML to other programs, pastes HTML from the web as Markdown, and keeps unsaved work for crash recovery."
deb mdperfect "" "" \
    "Markdown editor for the terminal, in a DOS style" \
    "mdperfect edits Markdown in a terminal, with menus in the style of DOS Edit, a markup view and a formatted view. It is one static binary."

# ------------------------------------------------------------------ .rpm
rpm_pkg() {
    local p="$1" requires="$2" recommends="$3" summary="$4" text="$5"
    local r="$STAGE/rpm-$p" top="$STAGE/rpmbuild"
    "tree_$p" "$r"
    mkdir -p "$top/SPECS"
    local spec="$top/SPECS/$p.spec"
    {
        echo "%global debug_package %{nil}"
        echo "%global __os_install_post %{nil}"
        echo "%define _build_id_links none"
        echo "Name: $p"
        echo "Version: $VERSION"
        echo "Release: $REL"
        echo "Summary: $summary"
        echo "License: MIT"
        echo "URL: $HOMEPAGE"
        echo "BuildArch: x86_64"
        echo "AutoReqProv: no"
        [ -n "$requires" ] && echo "Requires: $requires"
        for x in $recommends; do echo "Recommends: $x"; done
        echo
        echo "%description"
        echo "$text" | fold -s -w 72
        echo
        echo "%install"
        echo "mkdir -p %{buildroot}"
        echo "cp -a $r/. %{buildroot}/"
        echo
        echo "%files"
        (cd "$r" && find . -type f | sed 's|^\.||' | sort)
    } > "$spec"
    step "$p .rpm" rpmbuild -bb --quiet \
        --define "_topdir $top" --define "_rpmdir $DIST" \
        --define "_rpmfilename %%{NAME}-%%{VERSION}-%%{RELEASE}.%%{ARCH}.rpm" \
        "$spec"
}
rpm_pkg mdpad "glibc >= 2.35, libgcc" "libxkbcommon mesa-libEGL libwayland-client xdg-desktop-portal zenity" \
    "Markdown editor with a WYSIWYG view" \
    "mdpad edits Markdown in two views: the Markdown text with colors, and a formatted (WYSIWYG) view. Both views edit. It copies clean text and HTML to other programs, pastes HTML from the web as Markdown, and keeps unsaved work for crash recovery."
rpm_pkg mdperfect "" "" \
    "Markdown editor for the terminal, in a DOS style" \
    "mdperfect edits Markdown in a terminal, with menus in the style of DOS Edit, a markup view and a formatted view. It is one static binary."

# ------------------------------------------------------------------ summary
echo
echo "==== Files"
ls -l "$DIST"/*linux* "$DIST"/*.deb "$DIST"/*.rpm
echo
echo "Done. Next, on an Arch system (Omarchy): bash packaging/linux/arch/release-arch.sh"
echo "Log: $LOG"
