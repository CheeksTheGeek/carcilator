#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# xdma under Carcilator: build each configuration (shell + rtl/xdma_ref user design) and run the host programs on it, printing the
# PCIE4 result lines and exiting non-zero unless every run passed.
# Usage: tools/xdma/run_all.sh <scratch dir> [configs...]   (default: mm64 mm128 mm256 mm512 st64 st128 st256 st512)
# A config name is tools/xdma/samples/xdma_<name>.json. Programs: mm* -> xdma_regs xdma_mm xdma_irq xdma_perf xdma_mgmt xdma_noninc; st* -> xdma_st xdma_irq; *_4ch -> xdma_multi; *_dsc -> xdma_dsc_mm / xdma_dsc_st; bridge* -> xdma_bridge; *_msix also xdma_msix.
# Env: CPUS (default 1-2), PCIE4_PATH=fast|composed, EXTRA_RUN (more plusargs), BUILD_ARGS (extra build.sh / carcilator args).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
CFGS=${*:-mm64 mm128 mm256 mm512 st64 st128 st256 st512}
fail=0
for c in $CFGS; do
  d=$S/$c
  if ! timeout 3000 "$HERE/tools/xdma/build.sh" "$HERE/tools/xdma/samples/xdma_$c.json" "$d" ${BUILD_ARGS:-} > "$d.build.log" 2>&1; then
    echo "[$c] BUILD FAILED (see $d.build.log)"; fail=1; continue
  fi
  case $c in
    bridge*) progs="xdma_bridge" ;;
    st*_dsc) progs="xdma_dsc_st" ;;
    mm*_dsc) progs="xdma_dsc_mm" ;;
    *_4ch) progs="xdma_multi" ;;
    st*) progs="xdma_st xdma_irq" ;;
    *) progs="xdma_regs xdma_mm xdma_irq xdma_perf xdma_mgmt xdma_noninc" ;;
  esac
  # MSI-X configurations: the program that enables MSI-X and checks the delivery
  case $c in *_msix) progs="$progs xdma_msix" ;; esac
  for p in $progs; do
    (cd "$d" && timeout 1800 taskset -c "${CPUS:-1-2}" ./obj/Vtb +PCIE4_HOST=$p +PCIE4_CHECK +PCIE4_PATH=${PCIE4_PATH:-composed} ${EXTRA_RUN:-} > run_$p.log 2>&1)
    rc=$?
    echo "[$c $p] exit $rc"
    grep -E '^(PCIE4: (PASS|FAIL|xdma)|CHK-TL: (PASS|FAIL))|X/Z|\*\*\*Error' "$d/run_$p.log" | sed 's/^/    /'
    grep -q '^PCIE4: PASS' "$d/run_$p.log" && grep -q '^CHK-TL: PASS' "$d/run_$p.log" && [ $rc -eq 0 ] || fail=1
  done
done
exit $fail
