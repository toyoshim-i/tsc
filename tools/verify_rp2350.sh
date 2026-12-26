#!/bin/bash
# Build every RP2350 image and run the parity, RP2350, FC and profile checks.
# Usage: tools/verify_rp2350.sh [log-dir]
# Logs go to log-dir (default: target/verify). Exits non-zero if anything fails.
set -u
cd "$(dirname "$0")/.."
LOG=${1:-target/verify}
mkdir -p "$LOG"
AUN=third_party/aun/target/release/aun
UV="uv run -q --with pyelftools --with unicorn --with capstone --with py65 --with z80"
fail=0

for t in rp2350b_fc rp2350b_msx pico2_eval pico2_bench; do
    if ! $AUN build --release aun/$t.aun -o target/aun-${t//_/-} > "$LOG/build_$t.log" 2>&1; then
        echo "FAIL build $t: $(tail -1 "$LOG/build_$t.log")"; fail=1
    else
        echo "ok   build $(tail -1 "$LOG/build_$t.log")"
    fi
done

if cargo test --release -p tsc-synth -p tsc-synth-aun > "$LOG/cargo_test.log" 2>&1; then
    echo "ok   cargo test"
else
    echo "FAIL cargo test (see $LOG/cargo_test.log)"; fail=1
fi

for t in tools/test_cartridge_bus.py tools/test_rp2350_*.py tools/test_fc_*.py tools/test_msx_*.py tools/test_player_auto.py; do
    n=$(basename "$t" .py)
    if $UV "$t" > "$LOG/$n.log" 2>&1; then
        echo "ok   $n"
    else
        echo "FAIL $n: $(tail -1 "$LOG/$n.log" | cut -c1-100)"; fail=1
    fi
done

if uv run -q --with pyelftools --with unicorn tools/profile_rp2350.py fc pico msx > "$LOG/profile.txt" 2>&1; then
    echo "ok   profile ($LOG/profile.txt)"
else
    echo "FAIL profile (see $LOG/profile.txt)"; fail=1
fi

exit $fail
