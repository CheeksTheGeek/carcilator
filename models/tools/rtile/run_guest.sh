#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#
# A Linux guest under QEMU vfio-user-pci drives rtl/rtile_ref, which runs under Carcilator inside the generated R-tile shell; the
# simulation's root complex runs the `vfio_user` host program, so the guest's config/BAR accesses become TLPs and the endpoint's DMA
# and MSIs go to the guest's memory and interrupt controller. The guest driver is tools/guest/carc_ref_drv.c (the same register map as
# the Xilinx reference), vendor/device IDs from the configuration. Same harness as tools/guest/run_rtl_drv_test.sh.
# Usage: tools/rtile/run_guest.sh [x8|x16|x16w]       (default: x8)
# Env: S (scratch, default /mnt/bulk/carc-scratch-models/rtl-guest), CPUS (default 3), QEMU_TIMEOUT, SIM_TIMEOUT, DMA_TIMEOUT, DRV_ARGS.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=${S:-/mnt/bulk/carc-scratch-models/rtl-guest}
CPUS=${CPUS:-3}
M=${1:-x8}
export SIM_ARGS=${SIM_ARGS:-}
mkdir -p "$S/tmp"
export GUESTMOD=$S/guestmod BUILD=$S/guestmod TMPDIR=$S/tmp
G=$S/guest
[ -f "$G/initrd.cpio.gz" ] && [ "$G/initrd.cpio.gz" -nt "$HERE/tools/guest/carc_ref_drv.c" ] || "$HERE/tools/guest/mkinitrd.sh" "$G" > "$S/mkinitrd.log" 2>&1 || { echo "mkinitrd failed (see $S/mkinitrd.log)"; exit 1; }
cfg=$HERE/tools/rtile/samples/rtile_$M.json
d=$S/rtile_$M
if [ ! -x "$d/obj/Vtb" ] || [ -n "${REBUILD:-}" ] || [ -n "$(find "$HERE/crates/rtile-carc/src" "$HERE/crates/ptile-carc/src" "$HERE/crates/pcie4-carc/src" "$HERE/crates/rtile-axis/src" "$HERE/crates/vfio-user/src" "$HERE/rtl/rtile_ref/rtile_ref.sv" "$HERE"/tools/rtile/*.py "$cfg" -newer "$d/obj/Vtb" 2>/dev/null | head -1)" ]; then
  if ! CARCILATOR_TARGET_DIR=${RTILE_BUILD_TARGET:-/mnt/bulk/carc-target/rtl}-guest-$M timeout 3000 "$HERE/tools/rtile/build.sh" "$cfg" "$d" > "$d.build.log" 2>&1; then
    echo "[$M] BUILD FAILED (see $d.build.log)"; exit 1
  fi
fi
ids=$(python3 -I -c "import json,sys; c=json.load(open(sys.argv[1])); print('vendor=%s device=%s' % (c['PF0_VENDOR_ID'].lower(), c['PF0_DEVICE_ID'].lower()))" "$cfg")
W=$S/run_$M; mkdir -p "$W"; cp "$G"/initrd.cpio.gz "$G"/vmlinuz "$W"/
start=$(date +%s)
CARC_TEST="drv $ids dma_timeout_s=${DMA_TIMEOUT:-600} ${DRV_ARGS:-}" QEMU_TIMEOUT=${QEMU_TIMEOUT:-3600} SOCK_WAIT=${SOCK_WAIT:-30} SERVER_GRACE=60 \
  "$HERE/tools/guest/run_bar_test.sh" "$W" -- \
  bash -c 'cd "$0" && exec taskset -c "$1" timeout "$2" ./obj/Vtb +PCIE4_HOST=vfio_user +RTILE_CHECK $SIM_ARGS +PCIE4_VFIO_SOCK=$3' \
  "$d" "$CPUS" "${SIM_TIMEOUT:-3500}" > "$W/result.txt" 2>&1
rc=$?
echo "[$M] guest exit $rc, $(( $(date +%s) - start )) s wall"
cat "$W/result.txt"
grep -aE '^(PCIE4:|RTILE-CHK)|X/Z' "$W/server.log" | sed 's/^/    /'
grep -aq '^GUEST: PASS' "$W/guest.log" && grep -aq '^PCIE4: PASS' "$W/server.log" && grep -aq '^RTILE-CHK: PASS' "$W/server.log"
