#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build AMD's dma_ip_drivers QDMA Linux driver (GPL, github.com/Xilinx/dma_ip_drivers, QDMA/linux-kernel, commit a918c5196a09)
# against the PVE kernel headers, plus its dma-ctl / dma-to-device / dma-from-device tools as static binaries for the guest
# initramfs. The driver source is copied into scratch, never committed; changes the newer kernel needs are kept as patches in
# tools/qdma/driver-patches/ (applied in order, listed in the build log) so the unmodified source stays recoverable.
# Usage: tools/qdma/build_driver.sh [out dir]   Env: KVER (default 7.0.6-2-pve), SRC (an existing QDMA/linux-kernel checkout), CPUS (default 1).
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT=${1:-${QDMA_BUILD:-/mnt/bulk/carc-scratch-models/qdmi/drvbuild}}
KVER=${KVER:-7.0.6-2-pve}
SRC=${SRC:-/mnt/bulk/carc-scratch-models/qdma/dma_ip_drivers/QDMA/linux-kernel}
CPUS=${CPUS:-1}
LIBAIO=${LIBAIO:-/mnt/bulk/carc-scratch-models/qdmi/libaio/x/usr}   # libaio-dev unpacked without installing it (dpkg -x)
mkdir -p "$OUT"
[ -n "${SKIP_KO:-}" ] || rm -rf "$OUT/linux-kernel"
[ -n "${SKIP_KO:-}" ] || cp -r "$SRC" "$OUT/linux-kernel"
cd "$OUT/linux-kernel"
for p in "$HERE"/tools/qdma/driver-patches/*.patch; do
  [ -f "$p" ] || continue
  echo "patch: $p"
  patch -p1 < "$p"
done
[ -n "${SKIP_KO:-}" ] || taskset -c "$CPUS" make -s -j1 KDIR=/lib/modules/$KVER/build driver
for t in dma-to-device dma-from-device; do
  src=$(ls apps/$t/*.c)
  taskset -c "$CPUS" gcc -O2 -static -std=gnu99 -D_FILE_OFFSET_BITS=64 -D_GNU_SOURCE -D_LARGE_FILE_SOURCE -Iapps/include -Iapps/dma-utils -I"$LIBAIO/include" \
    -o "$OUT/$t" $src -L"$LIBAIO/lib/x86_64-linux-gnu" -laio -lpthread -lrt
done
taskset -c "$CPUS" gcc -O2 -static -std=gnu99 -D_FILE_OFFSET_BITS=64 -D_GNU_SOURCE -D_LARGE_FILE_SOURCE -Iapps/include -Iapps/dma-utils -Iapps/dma-ctl -I"$LIBAIO/include" \
  -o "$OUT/dma-ctl" apps/dma-ctl/*.c apps/dma-utils/*.c -L"$LIBAIO/lib/x86_64-linux-gnu" -laio -lpthread -lrt
cp bin/qdma-pf.ko "$OUT/" 2>/dev/null || find . -name 'qdma-pf.ko' -exec cp {} "$OUT/" \;
cp bin/qdma-vf.ko "$OUT/" 2>/dev/null || find . -name 'qdma-vf.ko' -exec cp {} "$OUT/" \;
git -C "$SRC/../.." rev-parse HEAD > "$OUT/driver-commit.txt" 2>/dev/null || true
ls -la "$OUT"/*.ko "$OUT"/dma-ctl "$OUT"/dma-to-device "$OUT"/dma-from-device
