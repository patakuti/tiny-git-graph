#!/usr/bin/env bash
# Packs a release build into dist/tgg-<version>-<platform>.(tar.gz|zip).
# Usage: scripts/package.sh linux|windows   (after `cargo build --release`; needs cargo-about)
set -euo pipefail
cd "$(dirname "$0")/.."

platform=$1
version=$(cargo metadata --no-deps --format-version 1 | sed 's/.*"name":"tiny-git-graph","version":"\([^"]*\)".*/\1/')
name="tgg-v$version-x86_64-$platform"
rm -rf "dist/$name"
mkdir -p "dist/$name"

case $platform in
  linux) cp target/release/tgg "dist/$name/" ;;
  windows) cp target/release/tgg.exe "dist/$name/" ;;
  *) echo "unknown platform: $platform" >&2; exit 2 ;;
esac
cp -r README.md LICENSE docs "dist/$name/"

# Crate licenses, then the notices of the embedded fonts, which are separate files in their crate.
notices="dist/$name/THIRD-PARTY-LICENSES.txt"
cargo about generate --locked --fail -o "$notices" about.hbs
fonts_manifest=$(cargo metadata --format-version 1 --locked |
  grep -o '"manifest_path":"[^"]*epaint_default_fonts-[^"]*"' | cut -d'"' -f4 | sed 's/\\\\/\//g')
fonts_dir="$(dirname "$fonts_manifest")/fonts"
for f in "$fonts_dir"/*.txt; do
  printf '\n%s\nEmbedded fonts: %s\n\n' "--------------------------------------------------------------------------------" "$(basename "$f")" >>"$notices"
  cat "$f" >>"$notices"
done

cd dist
if [ "$platform" = windows ]; then
  7z a -bso0 "$name.zip" "$name"
else
  tar -czf "$name.tar.gz" "$name"
fi
