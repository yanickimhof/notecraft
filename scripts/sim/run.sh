#!/bin/sh
# One simulated meeting from voices to notes, then the checks.
# Usage: scripts/sim/run.sh QUALITY MODE LIMIT [--overlap]     (quality: clean phone noisy far; mode: call room)
# Needs the speech models installed in NoteCraft and Ollama with qwen3.5:9b-mlx. Everything stays on this Mac.
set -e
cd "$(dirname "$0")/../.."
T=${CARGO_TARGET_DIR:-target}/release/examples
Q=${1:-clean}; M=${2:-call}; L=${3:-0}; O=${4:-}
TAG="$Q-$M-$L${O:+-overlap}"
OUT=${SIM_OUT:-/tmp/sim-out}
mkdir -p "$OUT" target/sim
"$T/simulate" --quality "$Q" --mode "$M" --limit "$L" $O 2>/dev/null | grep '^RESULT' | tee "$OUT/$TAG.result"
grep '^  \[' "target/sim/transcript-$TAG.md" | sed 's/^  //' > "$OUT/$TAG.transcript.txt"
"$T/notes_pipeline" "$OUT/$TAG.transcript.txt" scripts/sim/template-sim.md "Point comite de pilotage" "2026-12-17" "${SIM_MODEL:-qwen3.5:9b-mlx}" "$OUT/$TAG.notes.md" 2>/dev/null || true
python3 scripts/sim/check_notes.py "$OUT/$TAG.notes.md" | tee "$OUT/$TAG.checks" | tail -12
