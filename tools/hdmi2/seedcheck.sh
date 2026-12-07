#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Proof that +SEED changes the stimulus: run one built config (default scr_hi) with +SEED=1 and +SEED=2 and show that the PASS lines (clock count, number of SCDC accesses, frames,
# SSCPs: all of which depend on the seed-dependent start, polling and clock-off times) differ. Exits 1 if they are identical.
# Usage: tools/hdmi2/seedcheck.sh [config]     Env: OUT_ROOT (the one the build used)
set -u
CFG=${1:-scr_hi}
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/hdmi2/out}
BIN="$OUT_ROOT/$CFG/obj/Vtb"
[ -x "$BIN" ] || { echo "no built testbench $BIN (run tools/hdmi2/run_all.sh $CFG with this OUT_ROOT first)"; exit 2; }
a=$(taskset -c 2 prlimit --as=$((16*1024*1024*1024)) -- timeout 900 "$BIN" +SEED=1 +HDMI_QUIET 2>&1 | grep -m1 -E '^HDMI E2E (PASS|FAIL)')
b=$(taskset -c 2 prlimit --as=$((16*1024*1024*1024)) -- timeout 900 "$BIN" +SEED=2 +HDMI_QUIET 2>&1 | grep -m1 -E '^HDMI E2E (PASS|FAIL)')
echo "seed 1: $a"
echo "seed 2: $b"
[ -n "$a" ] && [ "$a" != "$b" ] && echo "the two seeds produce different runs" || { echo "SEEDS PRODUCE THE SAME RUN"; exit 1; }
