#!/bin/sh
# Instala LogViewer para el usuario actual: binario, entrada de menú e iconos.
# Uso: packaging/linux/install.sh [ruta al binario]   (por defecto target/release/logviewer)
# Con PREFIX=/usr/local (y sudo) se instala para todo el sistema.
set -e
cd "$(dirname "$0")/../.."
BIN="${1:-target/release/logviewer}"
PREFIX="${PREFIX:-$HOME/.local}"

install -Dm755 "$BIN" "$PREFIX/bin/logviewer"
install -Dm644 packaging/linux/logviewer.desktop "$PREFIX/share/applications/logviewer.desktop"
for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "icons/documento_lupa_${size}x${size}.png"         "$PREFIX/share/icons/hicolor/${size}x${size}/apps/logviewer.png"
done
# Refresca las cachés si las herramientas existen.
command -v update-desktop-database >/dev/null && update-desktop-database "$PREFIX/share/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" || true
echo "LogViewer instalado en $PREFIX"
