#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build AMD's dma_ip_drivers XDMA Linux driver (GPL, github.com/Xilinx/dma_ip_drivers, XDMA/linux-kernel) UNCHANGED against the
# PVE kernel headers, plus its dma_to_device / dma_from_device / reg_rw test tools as static binaries for the D8 guest
# initramfs (tools/guest/mkinitrd.sh picks them up from $OUT). The driver source is cloned/copied into scratch, never committed.
# Usage: tools/xdma/build_driver.sh [out dir]   Env: KVER (default 7.0.6-2-pve), SRC (an existing checkout), CPUS.
set -eu
OUT=${1:-${XDMA_BUILD:-/mnt/bulk/carc-scratch-models/xdma/drvbuild}}
KVER=${KVER:-7.0.6-2-pve}
SRC=${SRC:-/mnt/bulk/carc-scratch-models/xdma/src/dma_ip_drivers}
CPUS=${CPUS:-1-2}
[ -d "$SRC/XDMA/linux-kernel/xdma" ] || git clone -q --depth 1 https://github.com/Xilinx/dma_ip_drivers "$SRC"
mkdir -p "$OUT"
rm -rf "$OUT/xdma" "$OUT/include" "$OUT/tools"
cp -r "$SRC/XDMA/linux-kernel/xdma" "$SRC/XDMA/linux-kernel/include" "$SRC/XDMA/linux-kernel/tools" "$OUT/"
git -C "$SRC" rev-parse HEAD > "$OUT/driver-commit.txt"
# (the driver's Makefile derives its include dir from a relative path that out-of-tree kbuild does not resolve: pass it as KCFLAGS)
taskset -c "$CPUS" make -s -C /lib/modules/$KVER/build M="$OUT/xdma" KCFLAGS="-I$OUT/include" modules
for t in dma_to_device dma_from_device reg_rw; do
  gcc -O2 -static -std=c99 -D_FILE_OFFSET_BITS=64 -D_GNU_SOURCE -D_LARGE_FILE_SOURCE -o "$OUT/tools/$t" "$OUT/tools/$t.c" -lrt
done
ls -la "$OUT/xdma/xdma.ko" "$OUT/tools/dma_to_device" "$OUT/tools/dma_from_device" "$OUT/tools/reg_rw"
