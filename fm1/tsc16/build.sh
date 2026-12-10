#!/usr/bin/env bash
# Build TSC-16 firmware for M-VAVE FM-1 using only in-repo submodules:
#   third_party/aun      (Aun compiler with pi32v2 backend)
#   third_party/fm1-base (FM-1 platform layer + felucca-bsp)
#
# Usage:
#   ./fm1/tsc16/build.sh          # Build .fwsc firmware + run host simulator tests
#   ./fm1/tsc16/build.sh --host   # Build and run host simulator tests only
#   ./fm1/tsc16/build.sh --fwsc   # Build .fwsc firmware only
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
AUN_BIN="$ROOT/third_party/aun/target/release/aun"
FM1_BASE="$ROOT/third_party/fm1-base"
APP_DIR="$ROOT/fm1/tsc16"
AUN_OUT="$ROOT/target/aun-fm1-ctx"

DO_FWSC=1
DO_HOST=1
for arg in "$@"; do
    case "$arg" in
        --host) DO_FWSC=0 ;;
        --fwsc) DO_HOST=0 ;;
        *) echo "Unknown arg: $arg" >&2; exit 1 ;;
    esac
done

if [ "$DO_FWSC" -eq 1 ]; then
    if [ ! -x "$AUN_BIN" ]; then
        echo "==> Building Aun compiler (third_party/aun)..."
        cargo build --release --manifest-path "$ROOT/third_party/aun/Cargo.toml" -p aun-cli
    fi

    echo "==> Compiling TSC-16 Aun core for pi32v2 (44.1 kHz native)..."
    "$AUN_BIN" build --release --context "$ROOT/synth-aun/fm1_pi32v2.aun" -o "$AUN_OUT"
    # Temporary workaround until aun-pi32v2 fixes `>> (u)` in __aun_div_fixed_u32 and supports .app_ram section
    sed -e 's/ >> \([^ ]*\) (u)/ >> \1/g' -e 's/\.ram_text/.app_ram/g' \
        "$AUN_OUT/fm1_pi32v2.s" > "$AUN_OUT/fm1_pi32v2_fixed.s"

    echo "==> Building FM-1 .fwsc package via third_party/fm1-base..."
    (cd "$FM1_BASE" && uv run python3 tools/build.py "$APP_DIR")
fi

if [ "$DO_HOST" -eq 1 ]; then
    echo "==> Building & running FM-1 host simulator tests..."
    (cd "$FM1_BASE" && uv run python3 tools/build.py "$APP_DIR" --host)
    "$APP_DIR/build/host/tsc-16_host" "$APP_DIR/tests/ui_flow.txt" "$APP_DIR/build/host"
    "$APP_DIR/build/host/tsc-16_host" "$APP_DIR/tests/safe_mode.txt" "$APP_DIR/build/host"
fi
