#!/bin/sh
# Installs LogViewer for the current user: binary, menu entry and icons.
# Usage: packaging/linux/install.sh [path to the binary]   (default: target/release/logviewer)
# With PREFIX=/usr/local (and sudo) it is installed system-wide.
set -e
cd "$(dirname "$0")/../.."
BIN="${1:-target/release/logviewer}"
PREFIX="${PREFIX:-$HOME/.local}"

install -Dm755 "$BIN" "$PREFIX/bin/logviewer"
install -Dm644 packaging/linux/logviewer.desktop "$PREFIX/share/applications/logviewer.desktop"
for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "icons/logviewer_${size}x${size}.png" "$PREFIX/share/icons/hicolor/${size}x${size}/apps/logviewer.png"
done
# Refresh the caches if the tools exist.
command -v update-desktop-database >/dev/null && update-desktop-database "$PREFIX/share/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" || true
echo "LogViewer installed in $PREFIX"
