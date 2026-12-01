#!/usr/bin/env bash
# Construit dist/FastFPS-<version>-macos.dmg : application universelle (Apple Silicon + Intel).
# À lancer sur un Mac (ou sur un runner macOS de GitHub Actions).
# Usage : bash scripts/build-macos.sh [version]
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${1:-$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)}"
export MACOSX_DEPLOYMENT_TARGET=11.0

rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release -p fastfps --target aarch64-apple-darwin
cargo build --release -p fastfps --target x86_64-apple-darwin

APP=dist/FastFPS.app
rm -rf "$APP" dist/dmg dist/FastFPS-*-macos.dmg
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

# Un seul exécutable pour les deux architectures
lipo -create -output "$APP/Contents/MacOS/FastFPS" \
    target/aarch64-apple-darwin/release/fastfps \
    target/x86_64-apple-darwin/release/fastfps
sed "s/__VERSION__/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"

# Signature « ad hoc » : obligatoire pour lancer un binaire arm64 (pas une signature Apple).
codesign --force --deep --sign - "$APP"

# Image disque avec raccourci vers Applications
mkdir -p dist/dmg
cp -R "$APP" dist/dmg/
ln -s /Applications dist/dmg/Applications
cp packaging/LISEZMOI.txt dist/dmg/
hdiutil create -volname "FastFPS" -srcfolder dist/dmg -ov -format UDZO "dist/FastFPS-$VERSION-macos.dmg"
rm -rf dist/dmg

echo "OK : dist/FastFPS-$VERSION-macos.dmg"
