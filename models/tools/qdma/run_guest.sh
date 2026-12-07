#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#
# D8 full system for the qdma shell: a Linux guest under QEMU vfio-user-pci loads AMD's UNMODIFIED dma_ip_drivers QDMA PF driver
# (tools/qdma/build_driver.sh); dma-ctl creates MM and ST queues, dma-to-device / dma-from-device move a random file to the card
# (H2C) and back (C2H); the card is rtl/qdma_ref under Carcilator inside the generated qdma shell, the simulation's root complex
# runs the `vfio_user` host program, so the guest's config / BAR accesses become TLPs and the DMA engine's reads, writes and MSI-X
# go to the guest's memory and interrupt controller.
# Usage: tools/qdma/run_guest.sh [mode...]   mode = mm, st, both (default) or multi (4 MM + 2 ST queues transferring in parallel), run on the config mm_st512.
# Env: S (scratch, default /mnt/bulk/carc-scratch-models/qdmi/d8), CPUS (default 1: the simulation AND QEMU), SIZE (bytes per transfer,
#      default 4096), COUNT (default 1), QEMU_TIMEOUT (default 3600), SIM_TIMEOUT (default 3500), GUEST_ARGS (qdma-pf.ko module
#      parameters, e.g. mode=1), SIM_ARGS (extra plusargs), REBUILD=1, CFG (config name, default mm_st512), QEMU_EXTRA (default "-cpu max":
#      the driver times with RDTSCP, which the default qemu64 TCG CPU does not have: #UD in its interrupt handler).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
export QEMU_EXTRA=${QEMU_EXTRA:--cpu max}
S=${S:-/mnt/bulk/carc-scratch-models/qdmi/d8}
CPUS=${CPUS:-1}
MODES=${*:-both}
CFG=${CFG:-mm_st512}
mkdir -p "$S/tmp"
export TMPDIR=$S/tmp QDMA_BUILD=${QDMA_BUILD:-/mnt/bulk/carc-scratch-models/qdmi/drvbuild}
[ -f "$QDMA_BUILD/qdma-pf.ko" ] || "$HERE/tools/qdma/build_driver.sh" "$QDMA_BUILD" > "$S/driver.build.log" 2>&1 || { echo "driver build failed ($S/driver.build.log)"; exit 1; }
G=$S/guest
export GUESTMOD=$S/guestmod BUILD=$S/guestmod
if [ ! -f "$G/initrd.cpio.gz" ] || [ "$HERE/tools/guest/qdma_guest.sh" -nt "$G/initrd.cpio.gz" ] || [ "$QDMA_BUILD/qdma-pf.ko" -nt "$G/initrd.cpio.gz" ]; then
  "$HERE/tools/guest/mkinitrd.sh" "$G" > "$S/mkinitrd.log" 2>&1 || { echo "mkinitrd failed (see $S/mkinitrd.log)"; exit 1; }
fi
cfg=$HERE/tools/qdma/samples/qdma_$CFG.json
d=$S/sim_$CFG
if [ ! -x "$d/obj/Vtb" ] || [ -n "${REBUILD:-}" ] || [ -n "$(find "$HERE/crates/qdma-carc/src" "$HERE/crates/pcie4-carc/src" "$HERE/crates/vfio-user/src" "$HERE/rtl/qdma_ref" "$HERE"/tools/qdma/*.py "$cfg" -newer "$d/obj/Vtb" 2>/dev/null | head -1)" ]; then
  if ! timeout 3000 "$HERE/tools/qdma/build.sh" "$cfg" "$d" > "$d.build.log" 2>&1; then
    echo "[$CFG] BUILD FAILED (see $d.build.log)"; exit 1
  fi
fi
fail=0
for mode in $MODES; do
  W=$S/run_${CFG}_$mode; mkdir -p "$W"; cp "$G"/initrd.cpio.gz "$G"/vmlinuz "$W"/
  start=$(date +%s)
  CARC_TEST="qdma $mode ${SIZE:-4096} ${COUNT:-1} ${GUEST_ARGS:-}" QEMU_TIMEOUT=${QEMU_TIMEOUT:-3600} SOCK_WAIT=${SOCK_WAIT:-30} SERVER_GRACE=60 \
    taskset -c "$CPUS" "$HERE/tools/guest/run_bar_test.sh" "$W" -- \
    bash -c 'cd "$0" && exec timeout "$1" ./obj/Vtb +PCIE4_HOST=vfio_user +PCIE4_CHECK $2 +PCIE4_VFIO_SOCK=$3' \
    "$d" "${SIM_TIMEOUT:-3500}" "${SIM_ARGS:-+PCIE4_NONE}" > "$W/result.txt" 2>&1
  rc=$?
  echo "[$CFG $mode] guest exit $rc, $(( $(date +%s) - start )) s wall"
  cat "$W/result.txt"
  grep -aE '^(PCIE4:|CHK-TL:)|X/Z' "$W/server.log" | sed 's/^/    /'
  grep -aq '^GUEST: PASS' "$W/guest.log" && grep -aq '^PCIE4: PASS' "$W/server.log" && grep -aq '^CHK-TL: PASS' "$W/server.log" || fail=1
done
exit $fail
