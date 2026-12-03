#!/bin/bash
# Publie la version de Cargo.toml : construit l'AppImage (distrobox rustbuild),
# pousse main, crée le tag vX.Y.Z et la release GitHub avec l'AppImage
# (l'app se met à jour depuis la release la plus récente qui en contient une).
set -euo pipefail
cd "$(dirname "$0")"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ASSET="dist/HyperOuieCloudIIIBazzite-$VERSION-linux-x86_64.AppImage"
distrobox enter rustbuild -- ./build-appimage.sh
git push origin main
NOTES="${1:-Version $VERSION}"
gh release create "v$VERSION" "$ASSET" --title "Hyper Ouie Cloud III Bazzite $VERSION" --notes "$NOTES"
