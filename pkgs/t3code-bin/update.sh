#!/usr/bin/env bash
# Point pkgs/t3code-bin at the newest stable T3 Code release on GitHub.
# Reads the published checksums, so nothing big is downloaded here.
set -euo pipefail

repo="pingdotgg/t3code"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

tag="$(curl -fsSL "https://api.github.com/repos/$repo/releases/latest" |
  sed -nE 's/^  "tag_name": "([^"]+)".*/\1/p')"
version="${tag#v}"
if [ -z "$version" ]; then
  echo "No stable release found for $repo" >&2
  exit 1
fi
release="https://github.com/$repo/releases/download/$tag"

# electron-builder's metadata carries the AppImage's sha512 (base64).
appimage="$(curl -fsSL "$release/latest-linux.yml" |
  awk '/url: T3-Code-x86_64.AppImage/ { getline; sub(/^ *sha512: */, ""); print; exit }')"
cli_hex="$(curl -fsSL "$release/SHA256SUMS" |
  awk -v f="t3-$version-linux-x64.tar.gz" '$2 == f { print $1 }')"
if [ -z "$appimage" ] || [ -z "$cli_hex" ]; then
  echo "Missing checksums in $tag" >&2
  exit 1
fi
cli="$(nix hash convert --hash-algo sha256 --to sri "$cli_hex")"

current="$(sed -nE 's/.*"version": "([^"]+)".*/\1/p' "$here/source.json")"
cat >"$here/source.json" <<JSON
{
  "version": "$version",
  "appimage": "sha512-$appimage",
  "cli": "$cli"
}
JSON

if [ "$current" = "$version" ]; then
  echo "t3code-bin already at $version"
else
  echo "t3code-bin $current -> $version"
fi
