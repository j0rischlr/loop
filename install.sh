#!/usr/bin/env bash
set -euo pipefail

APP_NAME="loop"
BIN_DIR="$HOME/.local/bin"
APP_DIR="$HOME/.local/share/applications"
ICON_DIR="$HOME/.local/share/icons/hicolor/scalable/apps"

echo "==> Compilation de Loop en mode release..."
if ! command -v cargo >/dev/null 2>&1; then
    echo "Erreur : 'cargo' (Rust) est requis pour compiler Loop."
    echo "Installez Rust via : curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
    exit 1
fi

cargo build --release

echo "==> Installation du binaire, de l'icône et du lanceur..."
mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"

install -m 755 "target/release/$APP_NAME" "$BIN_DIR/$APP_NAME"

cat << 'EOF' > "$ICON_DIR/$APP_NAME.svg"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128">
  <rect width="128" height="128" rx="28" fill="#12151d"/>
  <circle cx="64" cy="64" r="34" fill="none" stroke="#8b7cff" stroke-width="11"/>
  <circle cx="80" cy="34" r="11" fill="#5ee0c5"/>
</svg>
EOF

cat << EOF > "$APP_DIR/$APP_NAME.desktop"
[Desktop Entry]
Type=Application
Name=Loop
Comment=Client musical pour Navidrome
Exec=$BIN_DIR/$APP_NAME
Icon=$ICON_DIR/$APP_NAME.svg
Terminal=false
Categories=AudioVideo;Audio;Music;Player;
StartupWMClass=AppWindow
EOF

update-desktop-database "$APP_DIR" 2>/dev/null || true
gtk-update-icon-cache "$HOME/.local/share/icons/hicolor" 2>/dev/null || true

echo "==> Loop est installé ! Vous pouvez le lancer depuis votre menu d'applications ou avec '$APP_NAME'."
