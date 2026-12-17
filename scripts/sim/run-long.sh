#!/bin/sh
# The long simulated meeting (scripts/sim/long.txt), from voices to notes, then the checks.
# Usage: scripts/sim/run-long.sh QUALITY MODE LIMIT
set -e
cd "$(dirname "$0")/../.."
T=${CARGO_TARGET_DIR:-target}/release/examples
Q=${1:-clean}; M=${2:-call}; L=${3:-6}
TAG="long-$Q-$M-$L"
OUT=${SIM_OUT:-/tmp/sim-out}
mkdir -p "$OUT" target/sim
"$T/simulate" --quality "$Q" --mode "$M" --limit "$L" --script scripts/sim/long.txt 2>/dev/null | grep '^RESULT' | tee "$OUT/$TAG.result"
grep '^  \[' "target/sim/transcript-$Q-$M-$L.md" | sed 's/^  //' > "$OUT/$TAG.transcript.txt"
wc -w "$OUT/$TAG.transcript.txt"
"$T/notes_pipeline" "$OUT/$TAG.transcript.txt" scripts/sim/template-sim.md "Point portail fournisseurs" "2026-12-17" "${SIM_MODEL:-qwen3.5:9b-mlx}" "$OUT/$TAG.notes.md" 2>&1 | tail -3
python3 scripts/sim/check_long.py "$OUT/$TAG.notes.md" | tee "$OUT/$TAG.checks"
