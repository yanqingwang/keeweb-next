#!/usr/bin/env bash
# Build the macOS installer (dmg + .app zip) for keeweb-next.
#
# Requirements (both already present in this workspace):
#   - Node 24 LTS at ~/.local/node24/node-v24.22.1-darwin-arm64
#     (the system node 26 breaks the legacy webpack/grunt toolchain setup)
#   - Rust toolchain (cargo/rustc on PATH)
#
# Output: release/KeeWeb-Next_<version>_<arch>.dmg and .app.zip

set -euo pipefail

cd "$(dirname "$0")"

NODE_DIR="${NODE24_DIR:-$HOME/.local/node24/node-v24.22.1-darwin-arm64}"
if [ -x "$NODE_DIR/bin/node" ]; then
    export PATH="$NODE_DIR/bin:$PATH"
fi
echo "node: $(node -v)  npm: $(npm -v)"

# The lockfile references keeweb git forks; npm 11 needs these flags plus a
# clean user config (the user's ~/.npmrc carries allow-scripts for other pkgs).
if [ ! -d node_modules ]; then
    npm_config_userconfig=/dev/null npm ci --allow-git=all --allow-remote=all --no-audit --no-fund
fi

# Web app first: src-tauri/tauri.conf.json bundles ../dist as frontendDist.
npm run build:web

# Native messaging helper; externalBin bundling expects the triple suffix.
node scripts/prepare-browser-host.mjs

# Native shell + installer bundles.
npx tauri build --bundles dmg,app

VERSION=$(node -p "require('./src-tauri/tauri.conf.json').version")
ARCH=$(uname -m)
case "$ARCH" in
    arm64) ARCH=aarch64 ;;
    x86_64) ARCH=x86_64 ;;
esac
BUNDLE=src-tauri/target/release/bundle
APP="$BUNDLE/macos/KeeWeb Next.app"
DMG="release/KeeWeb-Next_${VERSION}_${ARCH}.dmg"
ZIP="release/KeeWeb-Next_${VERSION}_${ARCH}.app.zip"

if [ -z "${APPLE_CERTIFICATE:-}" ]; then
    codesign --force --deep --sign - "$APP"
    codesign --verify --deep --strict "$APP"
    hdiutil create -volname "KeeWeb Next" -srcfolder "$APP" \
        -ov -format UDZO "$BUNDLE/dmg/KeeWeb Next_${VERSION}_${ARCH}.dmg"
fi

mkdir -p release
cp "$BUNDLE/dmg/KeeWeb Next_${VERSION}_${ARCH}.dmg" "$DMG"
(cd "$BUNDLE/macos" && zip -qry "$OLDPWD/$ZIP" "KeeWeb Next.app")

echo
ls -lh release/
shasum -a 256 "$DMG" "$ZIP" | tee "release/SHA256SUMS.txt"
