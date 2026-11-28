#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#
# D8 full system: a Linux guest under QEMU 11 vfio-user-pci drives the SystemVerilog reference endpoint rtl/pcie4_ref_ep, which
# runs under Carcilator inside the generated pcie4_uscale_plus shell; the simulation's root complex runs the `vfio_user` host
# program (crates/pcie4-carc/src/vfio.rs), so the guest's config/BAR accesses become TLPs and the endpoint's DMA and MSIs go to
# the guest's memory and interrupt controller. The guest driver is tools/guest/carc_ref_drv.c (vendor/device IDs from the
# width's IP configuration).
# Usage: tools/guest/run_rtl_drv_test.sh [widths...]       (default: 64)
# Env: S (scratch, default /mnt/bulk/carc-scratch-models/d8), CPUS (default 1-2), QEMU_TIMEOUT (default 3600), SIM_TIMEOUT
#      (default 3500), DMA_TIMEOUT (guest per-DMA wait in seconds, default 600), REBUILD=1 (rebuild the simulator even if present;
#      it is rebuilt anyway when a source it was built from is newer), TARGET_PREFIX (Carcilator target dirs, default
#      /mnt/bulk/carc-target/d8-w), DRV_ARGS (extra module parameters of the guest driver: msix=1, intx=1, flr=1, big_kib=1024),
#      QEMU_DELAY (seconds between the simulation's socket appearing and QEMU starting; see run_bar_test.sh),
#      SIM_ARGS (extra plusargs of the simulation, e.g. +PCIE4_VFIO_HOLD_LINK: the link stays in reset until the guest's first
#      config/BAR access arrives, so QEMU's realize-time traffic is answered while the link is down).
# The simulation binds the vfio-user socket at time 0 and has no simulated-time limit under the vfio_user host.
# Prints, per width, the GUEST line and the simulator's PCIE4/CHK-TL lines; exits non-zero unless every width passed.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=${S:-/mnt/bulk/carc-scratch-models/d8}
CPUS=${CPUS:-1-2}
WIDTHS=${*:-64}
mkdir -p "$S/tmp"
export GUESTMOD=$S/guestmod BUILD=$S/guestmod TMPDIR=$S/tmp
G=$S/guest
[ -f "$G/initrd.cpio.gz" ] && [ "$G/initrd.cpio.gz" -nt "$HERE/tools/guest/carc_ref_drv.c" ] || "$HERE/tools/guest/mkinitrd.sh" "$G" > "$S/mkinitrd.log" 2>&1 || { echo "mkinitrd failed (see $S/mkinitrd.log)"; exit 1; }
fail=0
for w in $WIDTHS; do
  cfg=$HERE/tools/pcie4/samples/pcie4_w${w}_refep.json
  d=$S/rtl$w
  if [ ! -x "$d/obj/Vtb" ] || [ -n "${REBUILD:-}" ] || [ -n "$(find "$HERE/crates/pcie4-carc/src" "$HERE/crates/vfio-user/src" "$HERE/rtl/pcie4_ref_ep/pcie4_ref_ep.sv" "$HERE/rtl/pcie4_ref_ep/ep_strad.sv" "$HERE"/tools/pcie4/*.py "$cfg" -newer "$d/obj/Vtb" 2>/dev/null | head -1)" ]; then
    if ! CARCILATOR_TARGET_DIR=${TARGET_PREFIX:-/mnt/bulk/carc-target/d8-w}$w \
         timeout 3000 "$HERE/tools/pcie4/build.sh" "$cfg" ref_ep "$d" --self-profile-args +PCIE4_HOST=dma_e2e > "$d.build.log" 2>&1; then
      echo "[$w] BUILD FAILED (see $d.build.log)"; fail=1; continue
    fi
  fi
  ids=$(python3 -I -c "import json,sys; c=json.load(open(sys.argv[1])); print('vendor=0x%s device=0x%s' % (c['vendor_id'].lower(), c['PF0_DEVICE_ID'].lower()))" "$cfg")
  W=$S/run$w; mkdir -p "$W"; cp "$G"/initrd.cpio.gz "$G"/vmlinuz "$W"/
  start=$(date +%s)
  # the server command gets the socket path appended; it becomes +PCIE4_VFIO_SOCK=<path>
  CARC_TEST="drv $ids dma_timeout_s=${DMA_TIMEOUT:-600} ${DRV_ARGS:-}" QEMU_TIMEOUT=${QEMU_TIMEOUT:-3600} SOCK_WAIT=${SOCK_WAIT:-30} SERVER_GRACE=60 \
    "$HERE/tools/guest/run_bar_test.sh" "$W" -- \
    bash -c 'cd "$0" && exec taskset -c "$1" timeout "$2" ./obj/Vtb +PCIE4_HOST=vfio_user +PCIE4_CHECK $3 +PCIE4_VFIO_SOCK=$4' \
    "$d" "$CPUS" "${SIM_TIMEOUT:-3500}" "${SIM_ARGS:-+PCIE4_NONE}" > "$W/result.txt" 2>&1
  rc=$?
  echo "[$w] guest exit $rc, $(( $(date +%s) - start )) s wall"
  cat "$W/result.txt"
  grep -aE '^(PCIE4:|CHK-TL:)|X/Z' "$W/server.log" | sed 's/^/    /'
  grep -aq '^GUEST: PASS' "$W/guest.log" && grep -aq '^PCIE4: PASS' "$W/server.log" && grep -aq '^CHK-TL: PASS' "$W/server.log" || fail=1
done
exit $fail
