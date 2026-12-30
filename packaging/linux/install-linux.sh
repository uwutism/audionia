#!/usr/bin/env bash
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --prefix)
      PREFIX="$2"
      shift 2
      ;;
    --prefix=*)
      PREFIX="${1#*=}"
      shift
      ;;
    --system)
      PREFIX="/usr/local"
      shift
      ;;
    -h|--help)
      echo "Usage: $0 [--prefix DIR | --system]"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

install -Dm755 "$SCRIPT_DIR/bin/audionia-desktop" "$PREFIX/bin/audionia-desktop"
install -Dm755 "$SCRIPT_DIR/bin/audionia-tailscale-desktop" "$PREFIX/bin/audionia-tailscale-desktop"
install -Dm644 "$SCRIPT_DIR/share/applications/com.audionia.app.desktop" "$PREFIX/share/applications/com.audionia.app.desktop"
install -Dm644 "$SCRIPT_DIR/share/applications/com.audionia.tailscale.desktop" "$PREFIX/share/applications/com.audionia.tailscale.desktop"
install -Dm644 "$SCRIPT_DIR/share/icons/hicolor/512x512/apps/audionia.png" "$PREFIX/share/icons/hicolor/512x512/apps/audionia.png"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Installed Audionia and Audionia Sync into $PREFIX"
echo "Run 'audionia-desktop' or 'audionia-tailscale-desktop', or launch from your application menu."
