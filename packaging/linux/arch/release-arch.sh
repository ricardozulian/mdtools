#!/usr/bin/env bash
# mdtools Arch packages (.pkg.tar.zst), made on an Arch system (Omarchy)
# from the Linux release archives in dist/<version>/. Run the Linux build
# (release-linux.ps1) first.
#
#     bash packaging/linux/arch/release-arch.sh [<version>]
#
# Output, in dist/<version>/:
#     mdpad-<v>-1-x86_64.pkg.tar.zst
#     mdperfect-<v>-1-x86_64.pkg.tar.zst
#     release-arch-<time>.log

set -u
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
cd "$ROOT" || exit 1
command -v makepkg >/dev/null || { echo "ERROR: makepkg not found (this is for Arch)"; exit 1; }

VERSION="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
[ -n "$VERSION" ] || { echo "ERROR: cannot read the version"; exit 1; }
DIST="$ROOT/dist/$VERSION"
PAD_TGZ="$DIST/mdpad-$VERSION-linux-x86_64.tar.gz"
PERFECT_TGZ="$DIST/mdperfect-$VERSION-linux-x86_64.tar.gz"
for f in "$PAD_TGZ" "$PERFECT_TGZ"; do
    if [ ! -f "$f" ]; then
        echo "ERROR: missing $f"
        echo "The Arch packages are made from the Linux .tar.gz files. Make them first,"
        echo "on the Windows PC:"
        echo "    powershell -ExecutionPolicy Bypass -File packaging\\release.ps1"
        echo "Then run this script again."
        exit 1
    fi
done
STAMP="$(date +%Y%m%d-%H%M%S)"
LOG="$DIST/release-arch-$STAMP.log"
exec > >(tee -a "$LOG") 2>&1

echo "mdtools $VERSION Arch packages, $STAMP"
# makepkg in a local folder, not on the share
WORK="$(mktemp -d "${TMPDIR:-/tmp}/mdtools-arch.XXXXXX")"
cp "$PAD_TGZ" "$PERFECT_TGZ" "$WORK/"
sed -e "s/@VERSION@/$VERSION/" \
    -e "s/@SUM_MDPAD@/'$(sha256sum "$PAD_TGZ" | cut -d' ' -f1)'/" \
    -e "s/@SUM_MDPERFECT@/'$(sha256sum "$PERFECT_TGZ" | cut -d' ' -f1)'/" \
    packaging/linux/arch/PKGBUILD > "$WORK/PKGBUILD"
(cd "$WORK" && PKGEXT=.pkg.tar.zst makepkg -f --noconfirm --nodeps) || {
    echo "STOPPED: makepkg failed (log: $LOG)"
    exit 1
}
cp "$WORK"/*.pkg.tar.zst "$DIST/"
rm -rf "$WORK"
echo
echo "==== Files"
ls -l "$DIST"/*.pkg.tar.zst
echo
echo "Install with: sudo pacman -U $DIST/mdpad-$VERSION-1-x86_64.pkg.tar.zst"
echo "Log: $LOG"
