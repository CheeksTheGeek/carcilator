#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#
# tools/rtile/run_guest.sh once per mode of tools/guest/run_rtl_drv_matrix.sh (same modes, same driver parameters), one verdict line each.
# Usage: tools/rtile/run_guest_matrix.sh [-m x8|x16|x16w] [mode...]     (default x8, all modes: default hold-link qemu-late msix intx flr ext big combined)
# Env: as run_guest.sh (S, CPUS, ...). intx additionally requires the core's "INTx Disable gated N line change(s)" line, as the pcie4 matrix.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
M=x8
[ "${1:-}" = "-m" ] && { M=$2; shift 2; }
MODES=${*:-default hold-link qemu-late msix intx flr ext big combined}
S=${S:-/mnt/bulk/carc-scratch-models/rtl-guest}
mkdir -p "$S"
fail=0
for m in $MODES; do
  case $m in
    default)   env_=("X=1") ;;
    hold-link) env_=("SIM_ARGS=+PCIE4_VFIO_HOLD_LINK") ;;
    qemu-late) env_=("QEMU_DELAY=15") ;;
    msix)      env_=("DRV_ARGS=msix=1") ;;
    intx)      env_=("DRV_ARGS=intx=1") ;;
    flr)       env_=("DRV_ARGS=flr=1") ;;
    ext)       env_=("DRV_ARGS=ext=1") ;;
    big)       env_=("DRV_ARGS=big_kib=1024") ;;
    combined)  env_=("DRV_ARGS=msix=1 flr=1 ext=1") ;;
    *) echo "unknown mode $m"; exit 2 ;;
  esac
  out=$S/matrix-$m-$M.txt
  env "${env_[@]}" S="$S" "$HERE/tools/rtile/run_guest.sh" "$M" > "$out" 2>&1
  rc=$?
  echo "[$m] exit $rc: $(grep -a '^GUEST:' "$out" | head -1)"
  grep -a 'function-level reset done\|^    PCIE4: PASS\|^    PCIE4: FAIL\|^    RTILE-CHK\|INTx Disable gated' "$out" | cut -c1-260
  [ $rc -eq 0 ] || fail=1
  if [ "$m" = intx ] && ! grep -aE 'PCIE4: INTx Disable gated [1-9][0-9]* line change' "$out" > /dev/null; then
    echo "    (the shell core never gated the INTx line by Interrupt Disable)"; fail=1
  fi
done
exit $fail
