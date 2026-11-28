#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#
# D8 full system for the xdma shell: a Linux guest under QEMU 11 vfio-user-pci loads AMD's UNMODIFIED dma_ip_drivers XDMA driver
# (tools/xdma/build_driver.sh), whose dma_to_device / dma_from_device tools move a random file to the card (H2C) and back (C2H); the
# card is rtl/xdma_ref under Carcilator inside the generated xdma shell, the simulation's root complex runs the `vfio_user` host
# program, so the guest's config / BAR accesses become TLPs and the DMA engine's reads, writes and MSIs go to the guest's memory and
# interrupt controller.
# Usage: tools/xdma/run_guest.sh [config...]   (default: mm128). A config is tools/xdma/samples/xdma_<name>.json; mm* runs the
#        memory-mapped test (H2C then C2H through the card's BRAM), st* the stream loopback; a name with _<n>ch (mm128_4ch) runs
#        every channel at once.
# Env: S (scratch, default /mnt/bulk/carc-scratch-models/xdma/d8), CPUS (default 1-2), SIZE (bytes per transfer, default 4096), COUNT
#      (default 1), QEMU_TIMEOUT (default 3600), SIM_TIMEOUT (default 3500), GUEST_ARGS (xdma.ko module parameters, e.g. interrupt_mode=1
#      for MSI, 2 for legacy), SIM_ARGS (extra plusargs), REBUILD=1.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=${S:-/mnt/bulk/carc-scratch-models/xdma/d8}
CPUS=${CPUS:-1-2}
CFGS=${*:-mm128}
mkdir -p "$S/tmp"
export TMPDIR=$S/tmp XDMA_BUILD=${XDMA_BUILD:-/mnt/bulk/carc-scratch-models/xdma/drvbuild}
[ -f "$XDMA_BUILD/xdma/xdma.ko" ] || "$HERE/tools/xdma/build_driver.sh" "$XDMA_BUILD" > "$S/driver.build.log" 2>&1 || { echo "driver build failed ($S/driver.build.log)"; exit 1; }
G=$S/guest
export GUESTMOD=$S/guestmod BUILD=$S/guestmod
if [ ! -f "$G/initrd.cpio.gz" ] || [ "$HERE/tools/guest/xdma_guest.sh" -nt "$G/initrd.cpio.gz" ] || [ "$XDMA_BUILD/xdma/xdma.ko" -nt "$G/initrd.cpio.gz" ]; then
  "$HERE/tools/guest/mkinitrd.sh" "$G" > "$S/mkinitrd.log" 2>&1 || { echo "mkinitrd failed (see $S/mkinitrd.log)"; exit 1; }
fi
fail=0
for c in $CFGS; do
  cfg=$HERE/tools/xdma/samples/xdma_$c.json
  d=$S/sim_$c
  if [ ! -x "$d/obj/Vtb" ] || [ -n "${REBUILD:-}" ] || [ -n "$(find "$HERE/crates/xdma-carc/src" "$HERE/crates/pcie4-carc/src" "$HERE/crates/vfio-user/src" "$HERE/rtl/xdma_ref" "$HERE"/tools/xdma/*.py "$cfg" -newer "$d/obj/Vtb" 2>/dev/null | head -1)" ]; then
    if ! timeout 3000 "$HERE/tools/xdma/build.sh" "$cfg" "$d" > "$d.build.log" 2>&1; then
      echo "[$c] BUILD FAILED (see $d.build.log)"; fail=1; continue
    fi
  fi
  case $c in st*) mode=st ;; *) mode=mm ;; esac
  nch=$(echo "$c" | sed -n 's/.*_\([0-9]\)ch.*/\1/p'); [ -n "$nch" ] && mode=$mode$nch
  ids=$(python3 -I -c "import json,sys; c=json.load(open(sys.argv[1])); print(c['pf0_device_id'].lower())" "$cfg")
  W=$S/run_$c; mkdir -p "$W"; cp "$G"/initrd.cpio.gz "$G"/vmlinuz "$W"/
  start=$(date +%s)
  CARC_TEST="xdma $mode ${SIZE:-4096} ${COUNT:-1} ${GUEST_ARGS:-}" QEMU_TIMEOUT=${QEMU_TIMEOUT:-3600} SOCK_WAIT=${SOCK_WAIT:-30} SERVER_GRACE=60 \
    "$HERE/tools/guest/run_bar_test.sh" "$W" -- \
    bash -c 'cd "$0" && exec taskset -c "$1" timeout "$2" ./obj/Vtb +PCIE4_HOST=vfio_user +PCIE4_CHECK $3 +PCIE4_VFIO_SOCK=$4' \
    "$d" "$CPUS" "${SIM_TIMEOUT:-3500}" "${SIM_ARGS:-+PCIE4_NONE}" > "$W/result.txt" 2>&1
  rc=$?
  echo "[$c] guest exit $rc, $(( $(date +%s) - start )) s wall (device 10ee:$ids)"
  cat "$W/result.txt"
  grep -aE '^(PCIE4:|CHK-TL:)|X/Z' "$W/server.log" | sed 's/^/    /'
  grep -aq '^GUEST: PASS' "$W/guest.log" && grep -aq '^PCIE4: PASS' "$W/server.log" && grep -aq '^CHK-TL: PASS' "$W/server.log" || fail=1
done
exit $fail
