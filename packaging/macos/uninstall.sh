#!/bin/sh
# Removes what the mdtools installer (.pkg) put on this Mac: mdpad.app,
# mdperfect, and this script. Your settings and documents stay.
#
#     sudo sh /usr/local/share/mdtools/uninstall.sh
#
# The settings are in ~/Library/Application Support/mdpad and
# ~/Library/Application Support/mdperfect. Delete them yourself if you
# want a clean start.

set -u
if [ "$(id -u)" != 0 ]; then
    echo "Run it with sudo: sudo sh $0"
    exit 1
fi

installed() { pkgutil --pkg-info "$1" >/dev/null 2>&1; }

if installed ai.idadox.mdpad; then
    rm -rf /Applications/mdpad.app
    pkgutil --forget ai.idadox.mdpad >/dev/null
    echo "mdpad is removed."
fi
if installed ai.idadox.mdperfect; then
    rm -f /usr/local/bin/mdperfect
    rm -rf /usr/local/share/doc/mdperfect
    pkgutil --forget ai.idadox.mdperfect >/dev/null
    echo "mdperfect is removed."
fi
if installed ai.idadox.mdtools; then
    pkgutil --forget ai.idadox.mdtools >/dev/null
fi
rm -rf /usr/local/share/mdtools
echo "Done. Your settings stay in ~/Library/Application Support."
