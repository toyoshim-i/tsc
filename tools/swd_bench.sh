#!/bin/sh
# Flash an Aun-built RP2350 ELF over SWD, run it, and dump the result block.
# Usage: tools/swd_bench.sh <elf> [words] [addr] [wait_s]
# Reads attach a debug session that disturbs the running core, so the script
# waits for the bench to finish and reads once (then retries if not done).
set -e
ELF=$1; N=${2:-32}; ADDR=${3:-0x2007FF00}; WAIT=${4:-3}
PR=${PROBE_RS:-$HOME/.cargo/bin/probe-rs}
$PR download --chip RP235x --binary-format elf "$ELF" >/dev/null 2>&1
$PR reset --chip RP235x >/dev/null 2>&1
sleep "$WAIT"
for i in 1 2 3; do
  out=$($PR read b32 --chip RP235x $ADDR $N 2>/dev/null) || true
  case "$out" in *c0de*) echo "$out"; exit 0;; esac
  sleep "$WAIT"
done
echo "timeout: no result marker" >&2; exit 1
