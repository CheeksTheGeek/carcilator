#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#
# Build the minimal Linux guest for the vfio-user bridge tests (PLAN.md D8): the host's PVE kernel + an initramfs holding
# busybox (and the shared libraries it needs), the uio modules, and the static guest test programs. The guest's /init runs
# the test named on the kernel command line (carc_test="bar_test 1234 5678 0 4096") and powers off.
# Usage: tools/guest/mkinitrd.sh <out dir>   -> <out dir>/initrd.cpio.gz, <out dir>/vmlinuz
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=$1
KVER=${KVER:-7.0.6-2-pve}
R=$OUT/root
rm -rf "$R" && mkdir -p "$R"/{bin,sbin,dev,proc,sys,tmp,lib/modules,lib64,usr/lib/x86_64-linux-gnu}
cp /usr/bin/busybox "$R/bin/"
for l in $(ldd /usr/bin/busybox | grep -o '/[^ ]*'); do mkdir -p "$R$(dirname $l)"; cp -L "$l" "$R$l"; done
for a in sh mount poweroff insmod cat ls echo sleep mkdir; do ln -sf busybox "$R/bin/$a"; done
for m in uio uio_pci_generic; do cp /lib/modules/$KVER/kernel/drivers/uio/$m.ko "$R/lib/modules/"; done
# The PCI test driver for carc_test="drv" (built out of tree against the PVE kernel headers).
make -s -C "$HERE" >/dev/null
cp "${GUESTMOD:-/mnt/bulk/carc-scratch-models/guestmod}/carc_ref_drv.ko" "$R/lib/modules/"
gcc -O2 -static -o "$R/bin/bar_test" "$HERE/bar_test.c"
# AMD's dma_ip_drivers XDMA driver and its test tools, built unmodified by tools/xdma/build_driver.sh (optional: carc_test="xdma ...")
XB=${XDMA_BUILD:-/mnt/bulk/carc-scratch-models/xdma/drvbuild}
if [ -f "$XB/xdma/xdma.ko" ]; then
  cp "$XB/xdma/xdma.ko" "$R/lib/modules/"
  for t in dma_to_device dma_from_device reg_rw; do cp "$XB/tools/$t" "$R/bin/"; done
  cp "$HERE/xdma_guest.sh" "$R/bin/xdma_guest.sh"; chmod +x "$R/bin/xdma_guest.sh"
  for a in head tail wc grep cmp dd; do ln -sf busybox "$R/bin/$a"; done
fi
# AMD's dma_ip_drivers QDMA PF driver, dma-ctl and the dma-to-device / dma-from-device tools, built by tools/qdma/build_driver.sh
# (optional: carc_test="qdma ...")
QB=${QDMA_BUILD:-/mnt/bulk/carc-scratch-models/qdmi/drvbuild}
if [ -f "$QB/qdma-pf.ko" ]; then
  cp "$QB/qdma-pf.ko" "$R/lib/modules/"
  [ -f "$QB/qdma-vf.ko" ] && cp "$QB/qdma-vf.ko" "$R/lib/modules/"
  for t in dma-ctl dma-to-device dma-from-device; do cp "$QB/$t" "$R/bin/"; done
  cp "$HERE/qdma_guest.sh" "$R/bin/qdma_guest.sh"; chmod +x "$R/bin/qdma_guest.sh"
  for a in head tail wc grep cmp dd cat printf rm dmesg; do ln -sf busybox "$R/bin/$a"; done
fi
cat > "$R/init" <<'EOF'
#!/bin/sh
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs dev /dev
insmod /lib/modules/uio.ko 2>/dev/null
insmod /lib/modules/uio_pci_generic.ko 2>/dev/null
t=$(sed -n 's/.*carc_test="\([^"]*\)".*/\1/p' /proc/cmdline 2>/dev/null)
[ -z "$t" ] && t=$(cat /proc/cmdline | tr ' ' '\n' | sed -n 's/^carc_test=//p' | tr ',' ' ')
echo "GUEST: running: $t"
case "$t" in
  drv*) insmod /lib/modules/carc_ref_drv.ko $(echo "$t" | cut -s -d' ' -f2-) ;;
  xdma*) /bin/sh /bin/xdma_guest.sh $(echo "$t" | cut -s -d' ' -f2-) ;;
  qdma*) /bin/sh /bin/qdma_guest.sh $(echo "$t" | cut -s -d' ' -f2-) ;;
  *) /bin/$t ;;
esac
echo "GUEST: done"
poweroff -f
EOF
chmod +x "$R/init"
ln -sf busybox "$R/bin/cut"; ln -sf busybox "$R/bin/sed"; ln -sf busybox "$R/bin/tr"
(cd "$R" && find . | cpio -o -H newc 2>/dev/null | gzip -9) > "$OUT/initrd.cpio.gz"
cp /boot/vmlinuz-$KVER "$OUT/vmlinuz"
ls -la "$OUT/initrd.cpio.gz" "$OUT/vmlinuz"
