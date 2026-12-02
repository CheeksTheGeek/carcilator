#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# The pcie4 environment with CHK-TL checking against the Base Specification revision of each era (`+PCIE4_SPEC_REV=`, docs/ref/pcie-versions.md):
#  * one clean dma_e2e run per Gen rate (the width-64 reference endpoint configured at 2.5 / 5.0 / 8.0 / 16.0 / 32.0 GT/s) at its era's revision:
#    Gen1 @1.0, Gen2 @2.0, Gen3 @3.0, Gen4 @4.0, Gen5 @5.0, each `PCIE4: PASS` and `CHK-TL: PASS`;
#  * the fault run on the Gen3 build, one TLP broken on purpose by a host program (`tl_fault_atomic`: a FetchAdd of 3 DW) under every revision:
#    `CHK-TL:AtomicLength` is reported at 3.0 and later and not at 1.0 and 2.0 (the AtomicOp type does not exist there);
#  * the Completion Timeout fault run on the same build (`cto_fault`, `+PCIE4_DEVCAP2_CTO=1` advertises Range A in Device Capabilities 2, the host program writes Completion
#    Timeout Value 0010b, 1 ms to 10 ms, into Device Control 2 and CHK-TL reads it from the configuration space, `+PCIE4_CTO_CHECK`): the endpoint DMA-reads
#    host memory, the host swallows the Completions and the run lasts 12 ms: `CHK-TL:CplTimeout` is reported from 2.0 (the programmed range ends at 10 ms) and not at 1.0
#    (no Device Control 2: the timer must expire by 50 ms, a limit the run does not reach).
#    A run counts only if the rule's own ID is in the CHK-TL verdict.
# Usage: tools/pcie4/run_spec_rev.sh <scratch dir>    Env: CPUS (default 1-15,17-31), PCIE4_BUILD_TARGET, PCIE4_TMPDIR, SKIP_BUILD=1.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=${1:?usage: run_spec_rev.sh <scratch dir>}
CPUS=${CPUS:-1-15,17-31}
mkdir -p "$S"
fail=0
declare -A REV=([1]=1.0 [2]=2.0 [3]=3.0 [4]=4.0 [5]=5.0)
for g in 1 2 3 4 5; do
  d=$S/g$g
  if [ -z "${SKIP_BUILD:-}" ]; then
    [ -n "${PCIE4_BUILD_TARGET:-}" ] && export CARCILATOR_TARGET_DIR=$PCIE4_BUILD_TARGET-g$g
    [ -n "${PCIE4_TMPDIR:-}" ] && { mkdir -p "$PCIE4_TMPDIR"; export TMPDIR=$PCIE4_TMPDIR; }
    CPUS=$CPUS timeout 3000 "$HERE/tools/pcie4/build.sh" "$HERE/tools/pcie4/samples/pcie4_w64_g${g}_refep.json" ref_ep "$d" --no-self-profile > "$d.build.log" 2>&1 \
      || { echo "[g$g] BUILD FAILED (see $d.build.log)"; fail=$((fail + 1)); continue; }
  fi
  log=$d/run.log
  (cd "$d" && timeout 1800 taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=dma_e2e +PCIE4_CHECK +PCIE4_SPEC_REV="${REV[$g]}" > "$log" 2>&1)
  if grep -q '^PCIE4: PASS' "$log" && grep -q '^CHK-TL: PASS' "$log"; then echo "PASS  Gen$g @ ${REV[$g]}: $(grep -m1 '^CHK-TL: PASS' "$log")"
  else echo "FAIL  Gen$g @ ${REV[$g]}: $(grep -m1 -E '^(PCIE4|CHK-TL): FAIL' "$log" | cut -c1-200)"; fail=$((fail + 1)); fi
done
d=$S/g3
# the Completion Timeout fault run lasts 12 ms of simulated time: its own build of the Gen3 testbench with a 40 ms limit (the default testbench limit is 2 ms)
if [ -z "${SKIP_BUILD:-}" ]; then
  [ -n "${PCIE4_BUILD_TARGET:-}" ] && export CARCILATOR_TARGET_DIR=$PCIE4_BUILD_TARGET-g3cto
  TB_ARGS="--limit-ns 40000000" CPUS=$CPUS timeout 3000 "$HERE/tools/pcie4/build.sh" "$HERE/tools/pcie4/samples/pcie4_w64_g3_refep.json" ref_ep "$S/g3cto" --no-self-profile > "$S/g3cto.build.log" 2>&1 \
    || { echo "[g3cto] BUILD FAILED (see $S/g3cto.build.log)"; fail=$((fail + 1)); }
fi
for prog in tl_fault_atomic:AtomicLength:3.0: cto_fault:CplTimeout:2.0:+PCIE4_DEVCAP2_CTO=1,+PCIE4_CTO_CHECK; do
  IFS=: read -r p rule first extra <<< "$prog"
  d=$S/g3; [ "$p" = cto_fault ] && d=$S/g3cto
  for rev in 1.0 2.0 3.0 4.0 5.0 6.0; do
    log=$S/$p.$rev.log
    (cd "$d" && timeout 1800 taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=$p +PCIE4_CHECK +PCIE4_SPEC_REV=$rev ${extra//,/ } > "$log" 2>&1)
    hit=0; grep -E '^CHK-TL: FAIL' "$log" | grep -q "$rule" && hit=1
    want=0; [ "$(printf '%s\n%s\n' "$first" "$rev" | sort -V | head -1)" = "$first" ] && want=1
    if grep -q 'timed out\|E2E TIMEOUT\|testbench time limit' "$log"; then echo "FAIL  $p @ $rev: timeout / time limit: $(grep -m1 'time limit\|timed out' "$log" | cut -c1-120)"; fail=$((fail + 1))
    elif ! grep -q '^CHK-TL: ' "$log"; then echo "FAIL  $p @ $rev: no CHK-TL verdict (the run did not finish)"; fail=$((fail + 1))
    elif [ "$hit" = "$want" ]; then echo "PASS  $p @ $rev: CHK-TL:$rule $([ "$hit" = 1 ] && echo reported || echo "not reported") (as the revision has it)"
    else echo "FAIL  $p @ $rev: CHK-TL:$rule hit=$hit want=$want: $(grep -m1 '^CHK-TL' "$log" | cut -c1-200)"; fail=$((fail + 1)); fi
  done
done
# Device Capabilities 2 without a Completion Timeout range (the default core): the Completion Timeout Value is RsvdP, the program reads Device Control 2 back
# and fails with the reason, so a range the endpoint does not advertise is never "programmed"
log=$S/cto_fault.nodevcap.log
(cd "$S/g3cto" && timeout 1800 taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=cto_fault +PCIE4_CHECK +PCIE4_SPEC_REV=6.0 +PCIE4_CTO_CHECK > "$log" 2>&1)
if grep -q 'advertises no such range' "$log" && grep -q '^PCIE4: FAIL' "$log"; then echo "PASS  cto_fault without +PCIE4_DEVCAP2_CTO: Completion Timeout Value is RsvdP, the program fails on the read back"
else echo "FAIL  cto_fault without +PCIE4_DEVCAP2_CTO: $(grep -m1 -E '^PCIE4: (PASS|FAIL)' "$log" | cut -c1-160)"; fail=$((fail + 1)); fi
n=$(ls "$S"/*/run.log "$S"/tl_fault_*.log "$S"/cto_fault.*.log 2>/dev/null | wc -l)
[ "$n" -gt 0 ] || { echo "no run executed"; exit 1; }
[ "$fail" = 0 ] && echo "ALL PASS ($n runs)" || echo "$fail FAILURE(S) ($n runs)"
exit "$fail"
