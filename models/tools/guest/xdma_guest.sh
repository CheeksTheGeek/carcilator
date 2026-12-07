#!/bin/sh
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Runs inside the D8 guest (busybox sh): AMD's unmodified dma_ip_drivers XDMA driver against the simulated xdma shell.
# Args (from carc_test="xdma <mode> <size> <count> [module params]"): mode mm (H2C then C2H through the card memory) or st (H2C into
# the stream loopback, C2H back); a channel count may follow (mm4, st4): every channel moves its own file at the same time, H2C
# channel k to C2H channel k (stream) or to its own card region (memory mapped, 64 KB apart: size <= 64 KB).
mode=$1; size=$2; count=$3; shift 3
nch=${mode#??}; mode=${mode%"$nch"}; [ -n "$nch" ] || nch=1
echo "GUEST: xdma: loading the driver ($*)"
insmod /lib/modules/xdma.ko "$@" || { echo "GUEST: FAIL (insmod xdma.ko)"; exit 1; }
sleep 1
ls /dev | grep xdma
ch=0
while [ $ch -lt "$nch" ]; do
  for d in xdma0_h2c_$ch xdma0_c2h_$ch; do [ -e /dev/$d ] || { echo "GUEST: FAIL (no /dev/$d)"; exit 1; }; done
  ch=$((ch + 1))
done
[ -e /dev/xdma0_control ] || { echo "GUEST: FAIL (no /dev/xdma0_control)"; exit 1; }
[ -e /dev/xdma0_h2c_$nch ] && { echo "GUEST: FAIL (more H2C channels than the $nch configured)"; exit 1; }
# identifiers through the control device (reg_rw: <dev> <addr> w): H2C0 at 0x0000, C2H0 at 0x1000, IRQ 0x2000, config 0x3000
for a in 0x0 0x1000 0x2000 0x3000; do /bin/reg_rw /dev/xdma0_control $a w; done
fail=0
ch=0
while [ $ch -lt "$nch" ]; do
  head -c "$size" /dev/urandom > /tmp/in$ch.bin
  [ "$(wc -c < /tmp/in$ch.bin)" -eq "$size" ] || { echo "GUEST: FAIL (no input data)"; exit 1; }
  rm -f /tmp/out$ch.bin
  ch=$((ch + 1))
done
# every channel at once: all H2C first, then all C2H
pids=""
ch=0
while [ $ch -lt "$nch" ]; do
  if [ "$mode" = mm ]; then
    /bin/dma_to_device -d /dev/xdma0_h2c_$ch -f /tmp/in$ch.bin -s "$size" -a $((4096 + ch * 65536)) -c "$count" &
  else
    /bin/dma_to_device -d /dev/xdma0_h2c_$ch -f /tmp/in$ch.bin -s "$size" -c "$count" &
  fi
  pids="$pids $!"
  ch=$((ch + 1))
done
for p in $pids; do wait $p || { echo "GUEST: FAIL (dma_to_device)"; exit 1; }; done
pids=""
ch=0
while [ $ch -lt "$nch" ]; do
  if [ "$mode" = mm ]; then
    /bin/dma_from_device -d /dev/xdma0_c2h_$ch -f /tmp/out$ch.bin -s "$size" -a $((4096 + ch * 65536)) -c "$count" &
  else
    /bin/dma_from_device -d /dev/xdma0_c2h_$ch -f /tmp/out$ch.bin -s "$size" -c "$count" &
  fi
  pids="$pids $!"
  ch=$((ch + 1))
done
for p in $pids; do wait $p || { echo "GUEST: FAIL (dma_from_device)"; exit 1; }; done
echo "GUEST: xdma interrupts:"; grep -i -E "xdma|msi" /proc/interrupts
# dma_from_device appends each of the `count` transfers to the output file: every copy must equal the input
ch=0
while [ $ch -lt "$nch" ]; do
  [ "$(wc -c < /tmp/out$ch.bin)" -eq $((size * count)) ] || { echo "GUEST: FAIL (channel $ch: read back $(wc -c < /tmp/out$ch.bin) bytes, want $((size * count)))"; exit 1; }
  k=0
  while [ $k -lt "$count" ]; do
    tail -c +$((k * size + 1)) /tmp/out$ch.bin | head -c "$size" | cmp - /tmp/in$ch.bin || { echo "GUEST: FAIL (channel $ch: data read back differs, transfer $k)"; exit 1; }
    k=$((k + 1))
  done
  ch=$((ch + 1))
done
# the AXI4-Lite user BAR (reference design: 0x00 scratch, 0x08 id, 0x04 [0] = usr_irq_req[0]) and the driver's user-interrupt device
if [ -e /dev/xdma0_user ]; then
  /bin/reg_rw /dev/xdma0_user 0x8 w
  /bin/reg_rw /dev/xdma0_user 0x0 w 0xc0ffee42
  /bin/reg_rw /dev/xdma0_user 0x0 w
  if [ -e /dev/xdma0_events_0 ]; then
    # the driver's events device blocks until user interrupt 0 arrives: raise it from the card, read the event, drop the request
    ( sleep 1; /bin/reg_rw /dev/xdma0_user 0x4 w 1 ) &
    n=$(dd if=/dev/xdma0_events_0 bs=4 count=1 2>/dev/null | wc -c)
    /bin/reg_rw /dev/xdma0_user 0x4 w 0
    [ "$n" -eq 4 ] || { echo "GUEST: FAIL (user interrupt event read $n bytes)"; exit 1; }
    echo "GUEST: user interrupt 0 delivered through /dev/xdma0_events_0"
  fi
fi
echo "GUEST: PASS (xdma: $mode x$nch channel(s), $size bytes x $count, every byte compared)"
