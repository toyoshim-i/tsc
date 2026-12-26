#!/bin/bash
# Assemble the GitHub Pages site: the index, the ROM transfer pages and the web synth.
# Usage: tools/build_site.sh [out-dir]   (default: target/site, replaced)
# Build Aun first: cargo build --release --manifest-path third_party/aun/Cargo.toml
set -eu
cd "$(dirname "$0")/.."
OUT=${1:-target/site}
(cd crates/tsc-web && trunk build --release --public-url ./)
rm -rf "$OUT"
mkdir -p "$OUT"
cp -r web/. "$OUT/"
cp assets/tsc16-icon.png assets/tsc16-logo.png "$OUT/"
cp -r target/tsc-web-dist "$OUT/synth"
touch "$OUT/.nojekyll"
echo "Site ready in $OUT"
