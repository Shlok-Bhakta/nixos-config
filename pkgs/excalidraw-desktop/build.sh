#!/bin/sh
# Bundle the web side into dist/ with esbuild (from nixpkgs in the Nix build;
# set ESBUILD to override). Fonts are copied next to it so Excalidraw never
# falls back to fetching them from esm.sh.
set -eu
cd "$(dirname "$0")"
ESBUILD=${ESBUILD:-esbuild}
rm -rf dist
mkdir -p dist
$ESBUILD src/main.tsx \
  --bundle --splitting --format=esm --platform=browser --target=es2022 \
  --conditions=production --jsx=automatic --minify --legal-comments=none \
  --define:process.env.NODE_ENV='"production"' \
  --outdir=dist --entry-names='[name]' \
  --chunk-names='chunks/[name]-[hash]' --asset-names='assets/[name]-[hash]' \
  --loader:.woff2=file --loader:.ttf=file --loader:.png=file --loader:.svg=file \
  --log-level=warning

# Excalidraw lists esm.sh as a second font source after EXCALIDRAW_ASSET_PATH.
# The CSP blocks it anyway; point it back at our own origin so it is never tried.
fallbacks=$(grep -rl 'https://esm.sh/' dist || true)
[ -n "$fallbacks" ] || { echo "build.sh: esm.sh fallback not found; check the Excalidraw bump" >&2; exit 1; }
sed -i 's#https://esm.sh/#tauri://localhost/#g' $fallbacks
if grep -rqE 'https?://esm\.sh' dist; then echo "build.sh: esm.sh still referenced" >&2; exit 1; fi

cp index.html dist/

# Window and desktop icons, rendered from data/icon.svg (Tauri embeds them at compile time).
if command -v rsvg-convert >/dev/null; then
  mkdir -p src-tauri/icons
  for size in 32 128 256 512; do
    rsvg-convert -w $size -h $size data/icon.svg -o src-tauri/icons/$size.png
  done
  mv src-tauri/icons/32.png src-tauri/icons/32x32.png
  mv src-tauri/icons/128.png src-tauri/icons/128x128.png
  mv src-tauri/icons/256.png src-tauri/icons/128x128@2x.png
  mv src-tauri/icons/512.png src-tauri/icons/icon.png
fi
cp -R node_modules/@excalidraw/excalidraw/dist/prod/fonts dist/fonts
