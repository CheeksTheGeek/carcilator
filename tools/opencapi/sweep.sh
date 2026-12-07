#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Seed sweep of the OpenCAPI end-to-end runs: SEEDS (default 20) seeds at each TL revision with the prebuilt testbenches of tools/opencapi/run_all.sh. Seed s draws the
# request mix, the data and s % 5 + 1 random wire errors per direction; every run must PASS with an empty rule set, every request completed and no read mismatch.
# Usage: tools/opencapi/sweep.sh [r0 r1 r2 ...]
# Env: OUT_ROOT (the SAME one the build used; default /mnt/bulk/carc-scratch-models/ocapi2/out), SEEDS, CPUS, RUN_TIMEOUT, JOBS (default 4, at most 6), MEM_BYTES, NREQ.
set -u
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/ocapi2/out}
SEEDS=${SEEDS:-20}
CPUS=${CPUS:-1-15,17-31}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
JOBS=${JOBS:-4}
[ "$JOBS" -le 6 ] || JOBS=6
MEM_BYTES=${MEM_BYTES:-17179869184}
NREQ=${NREQ:-120}
RUN_US_LIMIT=${RUN_US_LIMIT:-150}
CONFIGS=("$@")
[ ${#CONFIGS[@]} -gt 0 ] || CONFIGS=(r0 r1 r2)
RES="$OUT_ROOT/sweep.txt"
: > "$RES"
for c in "${CONFIGS[@]}"; do
  [ -x "$OUT_ROOT/$c/obj/Vtb" ] || { echo "no testbench $OUT_ROOT/$c/obj/Vtb (run run_all.sh first with the same OUT_ROOT)"; exit 1; }
done
one() {
  local c=$1 s=$2 out="$OUT_ROOT/$1/sweep_$2.log" line rules
  taskset -c "$CPUS" prlimit --as="$MEM_BYTES" -- timeout "$RUN_TIMEOUT" "$OUT_ROOT/$c/obj/Vtb" "+OC_SEED=$s" "+OC_ERRS=$((s % 5 + 1))" "+OC_RUN_US=$RUN_US_LIMIT" > "$out" 2>&1
  line=$(grep -E '^OC E2E (PASS|FAIL) \[tb\.host\]' "$out" | head -1)
  rules=$(grep -E '^OC RULES \[tb\.host\]' "$out" | head -1 | sed -E 's/^OC RULES \[tb\.host\] ?//')
  local n; n=$(echo "$line" | grep -oE 'nacks=[0-9]+' | head -1 | sed 's/nacks=//'); local cm; cm=$(echo "$line" | grep -oE 'completed=[0-9]+' | sed 's/completed=//')
  if echo "$line" | grep -q 'E2E PASS' && [ -z "$rules" ] && [ "${cm:-0}" -ge "$NREQ" ]; then echo "OK $c seed=$s nacks=${n:-0}" >> "$RES"; else echo "WRONG $c seed=$s: ${line:-no verdict} rules=[$rules]" >> "$RES"; fi
}
for c in "${CONFIGS[@]}"; do
  for s in $(seq 1 "$SEEDS"); do
    one "$c" "$s" &
    while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do wait -n; done
  done
done
wait
total=$(wc -l < "$RES"); ok=$(grep -c '^OK' "$RES"); nacks=$(grep '^OK' "$RES" | sed -E 's/.*nacks=//' | paste -sd+ | bc)
grep -v '^OK' "$RES" | head -20
echo "opencapi sweep: $total runs, $ok ok, $((total - ok)) wrong, NACK flits received by the host in the ok runs: ${nacks:-0}"
[ "$total" -gt 0 ] && [ "$ok" -eq "$total" ]
