#!/bin/sh
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Runs inside the D8 guest (busybox sh): AMD's unmodified dma_ip_drivers QDMA PF driver against the simulated qdma shell.
# Args (from carc_test="qdma <mode> <size> <count> [module params]"): mode mm (H2C then C2H through the card's AXI4 memory, queue 0),
# st (H2C stream into the user logic's loopback, the packet comes back on the C2H stream of the same queue 1 with its completion),
# or both (default), or multi (4 MM queues and 2 ST queues at the same time). Queues are created with dma-ctl exactly as the driver's README does, data moves with dma-to-device /
# dma-from-device.
mode=$1; size=$2; count=$3; shift 3
echo "GUEST: qdma: loading the driver ($*)"
insmod /lib/modules/qdma-pf.ko "$@" || { echo "GUEST: FAIL (insmod qdma-pf.ko)"; exit 1; }
sleep 1
bdf=""
for d in /sys/bus/pci/devices/*; do
  [ "$(cat $d/vendor)" = 0x10ee ] && bdf=${d##*/} && break
done
[ -n "$bdf" ] || { echo "GUEST: FAIL (no 10ee device in sysfs)"; exit 1; }
echo "GUEST: qdma: device $bdf"
ls /sys/bus/pci/devices/$bdf/qdma 2>&1 | head
# qdma<bus><dev><fn> as the driver names it: bus[15:12] dev[11:7]? the driver prints it: take it from the character devices it created
ls /dev | grep -i qdma
echo 16 > /sys/bus/pci/devices/$bdf/qdma/qmax || { echo "GUEST: FAIL (qmax)"; exit 1; }
b=${bdf#*:}; b=${b%%:*}; sl=${bdf#*:*:}; sl=${sl%%.*}; fn=${bdf##*.}
id=$(printf 'qdma%02x%03x' "0x$b" $(( (0x$sl << 4) | fn )))
echo "GUEST: qdma: dma-ctl device $id"
/bin/dma-ctl dev list || true
fail=0
run_mm() {
  /bin/dma-ctl $id q add idx 0 mode mm dir bi || return 1
  /bin/dma-ctl $id q start idx 0 dir bi || return 1
  head -c "$size" /dev/urandom > /tmp/mm_in.bin
  rm -f /tmp/mm_out.bin
  /bin/dma-to-device -d /dev/$id-MM-0 -f /tmp/mm_in.bin -s "$size" -a 0 -c "$count" || { echo "GUEST: FAIL (dma-to-device MM)"; return 1; }
  /bin/dma-from-device -d /dev/$id-MM-0 -f /tmp/mm_out.bin -s "$size" -a 0 -c "$count" || { echo "GUEST: FAIL (dma-from-device MM)"; return 1; }
  [ "$(wc -c < /tmp/mm_out.bin)" -eq $((size * count)) ] || { echo "GUEST: FAIL (MM read back $(wc -c < /tmp/mm_out.bin) bytes)"; return 1; }
  k=0
  while [ $k -lt "$count" ]; do
    tail -c +$((k * size + 1)) /tmp/mm_out.bin | head -c "$size" | cmp - /tmp/mm_in.bin || { echo "GUEST: FAIL (MM data differs, transfer $k)"; return 1; }
    k=$((k + 1))
  done
  /bin/dma-ctl $id q stop idx 0 dir bi
  /bin/dma-ctl $id q del idx 0 dir bi
  echo "GUEST: qdma MM: $size bytes x $count compared"
}
run_st() {
  /bin/dma-ctl $id q add idx 1 mode st dir bi || return 1
  /bin/dma-ctl $id q start idx 1 dir bi || return 1
  head -c "$size" /dev/urandom > /tmp/st_in.bin
  rm -f /tmp/st_out.bin
  /bin/dma-to-device -d /dev/$id-ST-1 -f /tmp/st_in.bin -s "$size" -c "$count" || { echo "GUEST: FAIL (dma-to-device ST)"; return 1; }
  /bin/dma-from-device -d /dev/$id-ST-1 -f /tmp/st_out.bin -s "$size" -c "$count" || { echo "GUEST: FAIL (dma-from-device ST)"; return 1; }
  [ "$(wc -c < /tmp/st_out.bin)" -eq $((size * count)) ] || { echo "GUEST: FAIL (ST read back $(wc -c < /tmp/st_out.bin) bytes)"; return 1; }
  k=0
  while [ $k -lt "$count" ]; do
    tail -c +$((k * size + 1)) /tmp/st_out.bin | head -c "$size" | cmp - /tmp/st_in.bin || { echo "GUEST: FAIL (ST data differs, transfer $k)"; return 1; }
    k=$((k + 1))
  done
  /bin/dma-ctl $id q stop idx 1 dir bi
  /bin/dma-ctl $id q del idx 1 dir bi
  echo "GUEST: qdma ST: $size bytes x $count compared"
}
# Several queues at the same time: NMM memory-mapped queues (idx 0..NMM-1) and NST stream queues (idx 8..) are all started, then every
# H2C transfer runs in parallel (one dma-to-device process per queue), then every C2H transfer in parallel; every byte is compared.
# MM queue k moves its data through the card's AXI4 memory at k*size.
run_multi() {
  nmm=4; nst=2
  idxs=""; k=0
  while [ $k -lt $nmm ]; do idxs="$idxs mm:$k"; k=$((k + 1)); done
  k=0
  while [ $k -lt $nst ]; do idxs="$idxs st:$((8 + k))"; k=$((k + 1)); done
  for e in $idxs; do
    m=${e%%:*}; i=${e##*:}
    /bin/dma-ctl $id q add idx $i mode $m dir bi || return 1
    /bin/dma-ctl $id q start idx $i dir bi || return 1
    head -c "$size" /dev/urandom > /tmp/in_$i.bin
    rm -f /tmp/out_$i.bin
  done
  pids=""
  for e in $idxs; do
    m=${e%%:*}; i=${e##*:}
    if [ $m = mm ]; then
      /bin/dma-to-device -d /dev/$id-MM-$i -f /tmp/in_$i.bin -s "$size" -a $((i * size)) -c "$count" &
    else
      /bin/dma-to-device -d /dev/$id-ST-$i -f /tmp/in_$i.bin -s "$size" -c "$count" &
    fi
    pids="$pids $!"
  done
  rc=0
  for p in $pids; do wait $p || rc=1; done
  [ $rc -eq 0 ] || { echo "GUEST: FAIL (a parallel dma-to-device failed)"; return 1; }
  echo "GUEST: qdma multi: $nmm MM + $nst ST H2C transfers done in parallel"
  pids=""
  for e in $idxs; do
    m=${e%%:*}; i=${e##*:}
    if [ $m = mm ]; then
      /bin/dma-from-device -d /dev/$id-MM-$i -f /tmp/out_$i.bin -s "$size" -a $((i * size)) -c "$count" &
    else
      /bin/dma-from-device -d /dev/$id-ST-$i -f /tmp/out_$i.bin -s "$size" -c "$count" &
    fi
    pids="$pids $!"
  done
  for p in $pids; do wait $p || rc=1; done
  [ $rc -eq 0 ] || { echo "GUEST: FAIL (a parallel dma-from-device failed)"; return 1; }
  echo "GUEST: qdma multi: C2H transfers done in parallel"
  for e in $idxs; do
    m=${e%%:*}; i=${e##*:}
    [ "$(wc -c < /tmp/out_$i.bin)" -eq $((size * count)) ] || { echo "GUEST: FAIL (queue $m $i read back $(wc -c < /tmp/out_$i.bin) bytes)"; return 1; }
    k=0
    while [ $k -lt "$count" ]; do
      tail -c +$((k * size + 1)) /tmp/out_$i.bin | head -c "$size" | cmp - /tmp/in_$i.bin || { echo "GUEST: FAIL (queue $m $i data differs, transfer $k)"; return 1; }
      k=$((k + 1))
    done
    /bin/dma-ctl $id q stop idx $i dir bi
    /bin/dma-ctl $id q del idx $i dir bi
    echo "GUEST: qdma multi $m queue $i: $size bytes x $count compared"
  done
}
case "$mode" in
  mm) run_mm || fail=1 ;;
  st) run_st || fail=1 ;;
  multi) run_multi || fail=1 ;;
  *) run_mm || fail=1; run_st || fail=1 ;;
esac
echo "GUEST: qdma driver log:"; dmesg | grep -i -E "qdma|bar|msi|mbox" | head -40
echo "GUEST: qdma interrupts:"; grep -i -E "qdma|msi" /proc/interrupts | head -8
[ $fail -eq 0 ] || { echo "GUEST: FAIL (qdma $mode)"; exit 1; }
echo "GUEST: PASS (qdma: $mode, $size bytes x $count, every byte compared)"
