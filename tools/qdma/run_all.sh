#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# qdma under Carcilator: build each configuration (shell + rtl/qdma_ref user design) and run the host programs on it, printing the
# PCIE4 result lines and exiting non-zero unless every run passed.
# Usage: tools/qdma/run_all.sh <scratch dir> [configs...]   (default: mm_st512 mm_st512_byp)
# A config name is tools/qdma/samples/qdma_<name>.json (mm_st512 / mm_st256 / mm_st128 = AXI-MM + AXI-ST at 512 / 256 / 128 bit, mm512, st512, *_byp,
# *_sriov). Programs: mm_st* -> qdma_regs qdma_mm qdma_st qdma_st_aggr qdma_multi; mm512 -> qdma_regs qdma_mm qdma_multi_mm;
# st512 -> qdma_regs qdma_st qdma_st_aggr qdma_multi_st; *_byp -> qdma_byp.
# Env: CPUS (default 1), PCIE4_PATH=fast|composed, EXTRA_RUN (more plusargs), BUILD_ARGS (extra build.sh / carcilator args).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
CFGS=${*:-mm_st512 mm_st512_byp}
fail=0
for c in $CFGS; do
  d=$S/$c
  if ! timeout 3000 "$HERE/tools/qdma/build.sh" "$HERE/tools/qdma/samples/qdma_$c.json" "$d" ${BUILD_ARGS:-} > "$d.build.log" 2>&1; then
    echo "[$c] BUILD FAILED (see $d.build.log)"; fail=1; continue
  fi
  case $c in
    *_byp) progs="qdma_byp" ;;
    *_sriov) progs="qdma_regs qdma_mm qdma_st qdma_sriov" ;;
    mm512) progs="qdma_regs qdma_mm qdma_multi_mm" ;;
    st512) progs="qdma_regs qdma_st qdma_st_aggr qdma_multi_st" ;;
    *) progs="qdma_regs qdma_mm qdma_st qdma_st_aggr qdma_multi" ;;
  esac
  for p in $progs; do
    (cd "$d" && timeout 1800 taskset -c "${CPUS:-1}" ./obj/Vtb +PCIE4_HOST=$p +PCIE4_CHECK +PCIE4_PATH=${PCIE4_PATH:-composed} ${EXTRA_RUN:-} > run_$p.log 2>&1)
    rc=$?
    echo "[$c $p] exit $rc"
    grep -E '^(PCIE4: (PASS|FAIL|qdma)|CHK-TL: (PASS|FAIL))|X/Z|\*\*\*Error' "$d/run_$p.log" | sed 's/^/    /'
    grep -q '^PCIE4: PASS' "$d/run_$p.log" && grep -q '^CHK-TL: PASS' "$d/run_$p.log" && [ $rc -eq 0 ] || fail=1
  done
done
exit $fail
