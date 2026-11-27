#!/bin/sh
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Runs inside the D8 guest (busybox sh): AMD's unmodified dma_ip_drivers XDMA driver against the simulated xdma shell.
# Args (from carc_test="xdma <mode> <size> <count> [module params]"): mode mm (H2C then C2H through the card memory) or
# st (H2C into the stream loopback, C2H back).
mode=$1; size=$2; count=$3; shift 3
echo "GUEST: xdma: loading the driver ($*)"
insmod /lib/modules/xdma.ko "$@" || { echo "GUEST: FAIL (insmod xdma.ko)"; exit 1; }
sleep 1
ls /dev | grep xdma
for d in xdma0_control xdma0_h2c_0 xdma0_c2h_0; do [ -e /dev/$d ] || { echo "GUEST: FAIL (no /dev/$d)"; exit 1; }; done
head -c "$size" /dev/urandom > /tmp/in.bin
[ "$(wc -c < /tmp/in.bin)" -eq "$size" ] || { echo "GUEST: FAIL (no input data)"; exit 1; }
# identifiers through the control device (reg_rw: <dev> <addr> w): H2C0 at 0x0000, C2H0 at 0x1000, IRQ 0x2000, config 0x3000
for a in 0x0 0x1000 0x2000 0x3000; do /bin/reg_rw /dev/xdma0_control $a w; done
if [ "$mode" = mm ]; then
  /bin/dma_to_device -d /dev/xdma0_h2c_0 -f /tmp/in.bin -s "$size" -a 0x1000 -c "$count" || { echo "GUEST: FAIL (dma_to_device)"; exit 1; }
  /bin/dma_from_device -d /dev/xdma0_c2h_0 -f /tmp/out.bin -s "$size" -a 0x1000 -c "$count" || { echo "GUEST: FAIL (dma_from_device)"; exit 1; }
else
  # stream: the loopback must hold the packet before C2H reads it; the H2C write ends with EOP
  /bin/dma_to_device -d /dev/xdma0_h2c_0 -f /tmp/in.bin -s "$size" -c "$count" || { echo "GUEST: FAIL (dma_to_device)"; exit 1; }
  /bin/dma_from_device -d /dev/xdma0_c2h_0 -f /tmp/out.bin -s "$size" -c "$count" || { echo "GUEST: FAIL (dma_from_device)"; exit 1; }
fi
echo "GUEST: xdma interrupts:"; grep -i -E "xdma|msi" /proc/interrupts
# dma_from_device appends each of the `count` transfers to the output file: every copy must equal the input
[ "$(wc -c < /tmp/out.bin)" -eq $((size * count)) ] || { echo "GUEST: FAIL (read back $(wc -c < /tmp/out.bin) bytes, want $((size * count)))"; exit 1; }
k=0
while [ $k -lt "$count" ]; do
  tail -c +$((k * size + 1)) /tmp/out.bin | head -c "$size" | cmp - /tmp/in.bin || { echo "GUEST: FAIL (data read back differs, transfer $k)"; exit 1; }
  k=$((k + 1))
done
# the AXI4-Lite user BAR (reference design: 0x00 scratch, 0x08 id)
if [ -e /dev/xdma0_user ]; then
  /bin/reg_rw /dev/xdma0_user 0x8 w
  /bin/reg_rw /dev/xdma0_user 0x0 w 0xc0ffee42
  /bin/reg_rw /dev/xdma0_user 0x0 w
fi
echo "GUEST: PASS (xdma: $mode $size bytes x $count, every byte compared)"
