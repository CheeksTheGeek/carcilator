#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#
# D8 full-system gap tests: tools/guest/run_rtl_drv_test.sh once per mode, one verdict line each.
#   default     the acceptance run (MSI): `GUEST: PASS (carc_ref_drv: 49 checks, 16 MSIs)`
#   hold-link   +PCIE4_VFIO_HOLD_LINK: QEMU's realize-time traffic arrives while the link is down (config reads deferred)
#   qemu-late   QEMU starts 15 s after the simulation has bound its socket, linked up, enumerated and gone idle
#   msix        MSI-X: four vectors, each run raises another (table programmed by the RC, eventfds per vector); plus a masked-vector
#               check: the guest masks vector 0 (IRQ_DISABLE_UNLAZY + disable_irq; the table control reads back masked), a DMA raises
#               it, no interrupt arrives while it is masked, the unmask delivers it (QEMU's pending bit: the PBA read at the PBA
#               offset reaches the endpoint, not QEMU, and the endpoint's table is the root complex's, so it is not what is
#               checked; the endpoint's own PBA is checked by the msix_pba host program and the testbench)
#   intx        legacy INTA: Assert/Deassert_INTx messages <-> the INTx eventfd, level re-raised after unmask; plus INTx Disable: with
#               the Command register's Interrupt Disable bit set the asserted line does not interrupt, clearing it delivers it. This
#               mode additionally REQUIRES the core's "PCIE4: INTx Disable gated N line change(s)" line (N >= 1): QEMU gates its
#               own INTx on its copy of the Command register, so the guest result alone would pass without the shell core honouring it
#   flr         a function-level reset (Device Control bit 15) between two full passes; the registers must be reset
#   ext         extended config space: the Device Serial Number capability at 0x100, the rest read-only zero
#   big         1 MiB through the DMA engine (32 DMAs of 32 KiB): no deadlock while the guest waits for the interrupts
#   combined    msix + flr + ext in one run
# Usage: tools/guest/run_rtl_drv_matrix.sh [-w <width>] [mode...]     (default width 64, all modes)
# Env: as run_rtl_drv_test.sh (S, CPUS, TARGET_PREFIX, ...).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
W=64
[ "${1:-}" = "-w" ] && { W=$2; shift 2; }
MODES=${*:-default hold-link qemu-late msix intx flr ext big combined}
S=${S:-/mnt/bulk/carc-scratch-models/d8}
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
  out=$S/matrix-$m-$W.txt
  env "${env_[@]}" "$HERE/tools/guest/run_rtl_drv_test.sh" "$W" > "$out" 2>&1
  rc=$?
  echo "[$m] exit $rc: $(grep -a '^GUEST:' "$out" | head -1)"
  # (the serving line carries what arrived before the link was up; keep that part, not the BAR list)
  grep -a 'serving\|function-level reset done\|^    PCIE4: PASS\|^    PCIE4: FAIL\|^    CHK-TL' "$out" |
    sed -e 's/(bound at time 0; .*\]);//' -e 's/^/    /' | cut -c1-260
  [ $rc -eq 0 ] || fail=1
  if [ "$m" = intx ] && ! grep -aE '^ *PCIE4: INTx Disable gated [1-9][0-9]* line change' "$out" > /dev/null; then
    echo "    (the shell core never gated cfg_interrupt_int by Interrupt Disable: INTx Disable not honoured by the core)"; fail=1
  fi
done
exit $fail
