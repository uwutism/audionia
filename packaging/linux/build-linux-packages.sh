#!/usr/bin/env bash
set -euo pipefail

VERSION="${VERSION:-0.1.0}"
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DIST_DIR="$ROOT_DIR/dist-linux"
STAGE_DIR="$DIST_DIR/Audionia-${VERSION}-x86_64-linux"

rm -rf "$DIST_DIR"
mkdir -p "$STAGE_DIR/bin" \
         "$STAGE_DIR/share/applications" \
         "$STAGE_DIR/share/icons/hicolor/512x512/apps"

echo "==> Building release binaries..."
cd "$ROOT_DIR"
cargo build --release -p audionia-desktop -p audionia-tailscale-desktop

cp "$ROOT_DIR/target/release/audionia-desktop" "$STAGE_DIR/bin/"
cp "$ROOT_DIR/target/release/audionia-tailscale-desktop" "$STAGE_DIR/bin/"
cp "$ROOT_DIR/packaging/linux/com.audionia.app.desktop" "$STAGE_DIR/share/applications/"
cp "$ROOT_DIR/packaging/linux/com.audionia.tailscale.desktop" "$STAGE_DIR/share/applications/"
cp "$ROOT_DIR/assets/audionia_logo.png" "$STAGE_DIR/share/icons/hicolor/512x512/apps/audionia.png"
cp "$ROOT_DIR/packaging/linux/install-linux.sh" "$STAGE_DIR/install.sh"
cp "$ROOT_DIR/LICENSE" "$STAGE_DIR/LICENSE"
chmod +x "$STAGE_DIR/install.sh" "$STAGE_DIR/bin/audionia-desktop" "$STAGE_DIR/bin/audionia-tailscale-desktop"

echo "==> Creating portable tarball..."
TAR_NAME="Audionia-${VERSION}-x86_64-linux.tar.gz"
tar -C "$DIST_DIR" -czf "$DIST_DIR/$TAR_NAME" "Audionia-${VERSION}-x86_64-linux"

if command -v dpkg-deb >/dev/null 2>&1; then
  echo "==> Creating Debian/Ubuntu .deb package..."
  DEB_ROOT="$DIST_DIR/deb-pkg"
  mkdir -p "$DEB_ROOT/DEBIAN" \
           "$DEB_ROOT/usr/bin" \
           "$DEB_ROOT/usr/share/applications" \
           "$DEB_ROOT/usr/share/icons/hicolor/512x512/apps" \
           "$DEB_ROOT/usr/share/doc/audionia"

  cat > "$DEB_ROOT/DEBIAN/control" <<EOF
Package: audionia
Version: ${VERSION}
Section: sound
Priority: optional
Architecture: amd64
Depends: libasound2, libfontconfig1, libfreetype6, libxkbcommon0, libx11-6, libxcb1, libwayland-client0, libgl1
Recommends: zenity | kdialog, xdg-utils, tailscale
Maintainer: Audionia Contributors <https://github.com/uwutism/audionia>
Description: Cross-platform ebook reader and audiobook player
 Audionia combines an offline-first ebook reader (EPUB, FB2, PDF, TXT) and
 audiobook player (MP3, M4B, M4A, FLAC, OGG, OPUS) with optional Tailscale
 companion sync (Audionia Sync).
EOF

  install -m755 "$STAGE_DIR/bin/audionia-desktop" "$DEB_ROOT/usr/bin/audionia-desktop"
  install -m755 "$STAGE_DIR/bin/audionia-tailscale-desktop" "$DEB_ROOT/usr/bin/audionia-tailscale-desktop"
  install -m644 "$STAGE_DIR/share/applications/com.audionia.app.desktop" "$DEB_ROOT/usr/share/applications/"
  install -m644 "$STAGE_DIR/share/applications/com.audionia.tailscale.desktop" "$DEB_ROOT/usr/share/applications/"
  install -m644 "$STAGE_DIR/share/icons/hicolor/512x512/apps/audionia.png" "$DEB_ROOT/usr/share/icons/hicolor/512x512/apps/audionia.png"
  install -m644 "$ROOT_DIR/LICENSE" "$DEB_ROOT/usr/share/doc/audionia/LICENSE"

  DEB_NAME="audionia_${VERSION}_amd64.deb"
  dpkg-deb --build --root-owner-group "$DEB_ROOT" "$DIST_DIR/$DEB_NAME"
  rm -rf "$DEB_ROOT"
fi

echo "==> Writing SHA256SUMS-linux.txt..."
(
  cd "$DIST_DIR"
  sha256sum ./*.tar.gz ./*.deb 2>/dev/null || sha256sum ./*.tar.gz
) > "$DIST_DIR/SHA256SUMS-linux.txt"

ls -lh "$DIST_DIR"
