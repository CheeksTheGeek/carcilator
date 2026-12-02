#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# qdma under Carcilator: build each configuration (shell + rtl/qdma_ref user design) and run the host programs on it, printing the
# PCIE4 result lines and exiting non-zero unless every run passed.
# Usage: tools/qdma/run_all.sh <scratch dir> [configs...]   (default: mm_st512 mm_st512_byp)
# A config name is tools/qdma/samples/qdma_<name>.json (mm_st512 / mm_st256 / mm_st128 = AXI-MM + AXI-ST at 512 / 256 / 128 bit, mm512, st512, *_byp,
# *_sriov). Programs: mm_st* -> qdma_regs qdma_mm qdma_st qdma_st_aggr qdma_multi qdma_axil; mm512 -> qdma_regs qdma_mm qdma_multi_mm qdma_axil;
# st512 -> qdma_regs qdma_st qdma_st_aggr qdma_multi_st qdma_axil; *_byp (mm_st512_byp, mm_st256_byp, mm_st128_byp) -> qdma_byp. qdma_axil reads the BAR2 register
# block of rtl/qdma_ref and asserts the concurrency counters of the user design; with a stream side the run also gates on >= 2 C2H packets in flight.
# st512_byp (AXI-Stream-only IP with descriptor bypass, the Xilinx/open-nic-shell configuration) -> qdma_byp_st (stream bypass user design
# rtl/qdma_ref/qdma_user_byp_st.sv). Config `st512_byp_fault<N>` = the same IP with the user design's FAULT=N (gen_tb.py --byp-fault N): the run
# must END IN `PCIE4: FAIL` and its log must carry the rule id of that fault (1 BYP-ST-SOP, 2 BYP-ST-EOP-ONLY, 3 BYP-Q, 4 BYP-ST-NODMA);
# a fault run counts only if its own rule id appears.
# Negative control: TB_ARGS=--serial (a user design that serves one burst / packet at a time) must make qdma_axil FAIL.
# Env: CPUS (default 1), PCIE4_PATH=fast|composed, EXTRA_RUN (more plusargs), BUILD_ARGS (extra build.sh / carcilator args).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
CFGS=${*:-mm_st512 mm_st512_byp}
fail=0
for c in $CFGS; do
  d=$S/$c
  base=$c; fault=0
  case $c in *_fault[0-9]*) base=${c%_fault*}; fault=${c##*_fault} ;; esac
  if ! TB_ARGS="${TB_ARGS:-} $([ "$fault" != 0 ] && echo "--byp-fault $fault")" timeout 3000 "$HERE/tools/qdma/build.sh" "$HERE/tools/qdma/samples/qdma_$base.json" "$d" ${BUILD_ARGS:-} > "$d.build.log" 2>&1; then
    echo "[$c] BUILD FAILED (see $d.build.log)"; fail=1; continue
  fi
  case $c in
    st512_byp*) progs="qdma_byp_st" ;;
    *_byp) progs="qdma_byp" ;;
    *_sriov) progs="qdma_regs qdma_mm qdma_st qdma_sriov" ;;
    mm512) progs="qdma_regs qdma_mm qdma_multi_mm qdma_axil" ;;
    st512) progs="qdma_regs qdma_st qdma_st_aggr qdma_multi_st qdma_axil" ;;
    *) progs="qdma_regs qdma_mm qdma_st qdma_st_aggr qdma_multi qdma_axil" ;;
  esac
  for p in $progs; do
    (cd "$d" && timeout 1800 taskset -c "${CPUS:-1}" ./obj/Vtb +PCIE4_HOST=$p +PCIE4_CHECK +PCIE4_PATH=${PCIE4_PATH:-composed} ${EXTRA_RUN:-} > run_$p.log 2>&1)
    rc=$?
    echo "[$c $p] exit $rc"
    grep -E '^(PCIE4: (PASS|FAIL|qdma)|CHK-TL: (PASS|FAIL))|X/Z|\*\*\*Error' "$d/run_$p.log" | sed 's/^/    /'
    if [ "$fault" != 0 ]; then
      # a fault run passes only when the program FAILED and the log carries the rule id of the injected fault
      case $fault in 1) rule=BYP-ST-SOP ;; 2) rule=BYP-ST-EOP-ONLY ;; 3) rule=BYP-Q ;; 4) rule=BYP-ST-NODMA ;; *) rule=NONE ;; esac
      if [ $rc -ne 0 ] || grep -q '^PCIE4: FAIL' "$d/run_$p.log"; then
        if grep -q "qdma: $rule" "$d/run_$p.log"; then echo "    FAULT $fault: failed as required, rule $rule reported"; else echo "    FAULT $fault: failed but rule $rule NOT reported"; fail=1; fi
      else
        echo "    FAULT $fault: the run PASSED (the fault was not detected)"; fail=1
      fi
      continue
    fi
    grep -q '^PCIE4: PASS' "$d/run_$p.log" && grep -q '^CHK-TL: PASS' "$d/run_$p.log" && [ $rc -eq 0 ] || fail=1
    if [ "$p" = qdma_axil ] && [ "$c" != mm512 ]; then
      # gate: the reference user logic made the DMA carry several C2H packets at once (the engine's peak, printed at the end of the run)
      n=$(sed -n 's/.* \([0-9][0-9]*\) C2H packets in flight.*/\1/p' "$d/run_$p.log" | tail -1)
      if [ "${n:-0}" -ge 2 ]; then echo "    GATE: $n C2H packets in flight (>= 2)"; else echo "    GATE FAILED: C2H packets in flight '${n:-none}' (< 2)"; fail=1; fi
    fi
  done
done
exit $fail
