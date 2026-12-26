#!/bin/bash
# Assemble the GitHub Pages site: the index, the ROM transfer pages, the song manager
# with its players, and the web synth.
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
python3 examples/fc-player/pack_flash.py --image "$OUT/players/fc.bin"
python3 examples/msx2-player/pack_flash.py --image "$OUT/players/msx.bin"
cargo build --release --target wasm32-unknown-unknown -p tsc-bank-wasm
cp target/wasm32-unknown-unknown/release/tsc_bank_wasm.wasm "$OUT/players/bank.wasm"
touch "$OUT/.nojekyll"
echo "Site ready in $OUT"
