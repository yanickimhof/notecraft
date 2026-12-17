#!/bin/sh
# Same as run.sh, with the audio cleaned before the transcription (high-pass filter and level), to measure its worth.
# Usage: scripts/sim/run-prep.sh QUALITY MODE LIMIT
set -e
cd "$(dirname "$0")/../.."
T=${CARGO_TARGET_DIR:-target}/release/examples
Q=${1:-noisy}; M=${2:-call}; L=${3:-6}
TAG="$Q-$M-$L-prep"
OUT=${SIM_OUT:-/tmp/sim-out}
mkdir -p "$OUT" target/sim
"$T/simulate" --quality "$Q" --mode "$M" --limit "$L" --prep 2>/dev/null | grep '^RESULT' | tee "$OUT/$TAG.result"
grep '^  \[' "target/sim/transcript-$TAG.md" | sed 's/^  //' > "$OUT/$TAG.transcript.txt"
"$T/notes_pipeline" "$OUT/$TAG.transcript.txt" scripts/sim/template-sim.md "Point comite de pilotage" "2026-12-17" "${SIM_MODEL:-qwen3.5:9b-mlx}" "$OUT/$TAG.notes.md" 2>/dev/null || true
python3 scripts/sim/check_notes.py "$OUT/$TAG.notes.md" | tee "$OUT/$TAG.checks" | tail -12
