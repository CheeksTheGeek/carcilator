#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Seed sweep of the F-tile / GTS shell end-to-end runs (the PCIe hosts have no random stimulus of their own: a seed selects the jitter and the traffic): for every seed the host program
# (pio_smoke / dma_e2e / msix_pba in turn), the path (composed / fast), TX backpressure (`+<FAM>_TX_STALL=<period>,<low>`) and, for the F-tile, the RX readyLatency
# (`+FTILE_RX_LAT=<0..27>`), for the GTS shell the RX gap (`+GTS_RX_GAP=<period>,<low>`), derived from the seed by a fixed integer hash. A run counts as PASS only with its
# `PCIE4: PASS` and `<FAM>-CHK: PASS` lines and exit status 0. Uses binaries of `tools/<fam>/prebuild.sh` in the SAME scratch dir (the tags of run_all.sh).
# Usage: tools/ftile/sweep.sh <ftile|gts> <scratch dir> <seeds N> [tag ...]      default tags: ftile: x16 x8 x4 mp2x8 sr8; gts: g4x8 g4x4 g3x4
# Env: JOBS (parallel runs, default 12), CPUS (default 1-15,17-31), RUN_TIMEOUT (s, default 1200)
set -u
FAM=${1:?ftile|gts}; S=${2:?scratch dir}; N=${3:?seeds}; shift 3
TAGS=${*:-$([ "$FAM" = gts ] && echo "g4x8 g4x4 g3x4" || echo "x16 x8 x4 mp2x8 sr8")}
JOBS=${JOBS:-12}
CPUS=${CPUS:-1-15,17-31}
RUN_TIMEOUT=${RUN_TIMEOUT:-1200}
U=$(echo "$FAM" | tr a-z A-Z)
OUT=$S/sweep
mkdir -p "$OUT"
hash() { echo $(( ($1 * 2654435761 + $2 * 40503 + 12345) % 4294967296 )); }
pids=()
total=0; pass=0; failed=()
run_one() {  # tag seed
  local tag=$1 seed=$2 h
  h=$(hash "$seed" "${#tag}")
  local progs=(pio_smoke dma_e2e msix_pba) paths=(composed fast)
  local prog=${progs[$((h % 3))]} path=${paths[$(((h >> 3) % 2))]}
  local period=$((4 + (h >> 5) % 9)) low=$((1 + (h >> 9) % 3))
  local extra="+${U}_TX_STALL=$period,$low"
  if [ "$FAM" = ftile ]; then extra="$extra +FTILE_RX_LAT=$(((h >> 12) % 28))"; else extra="$extra +GTS_RX_GAP=$((3 + (h >> 12) % 7)),$((1 + (h >> 16) % 2))"; fi
  local host2=""
  case $tag in mp*) host2="+PORT1_PCIE4_HOST=dma_e2e";; esac
  local log=$OUT/$tag-s$seed.log
  (cd "$S/$tag" && timeout "$RUN_TIMEOUT" prlimit --as=$((16*1024*1024*1024)) -- taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=$prog $host2 +${U}_CHECK +PCIE4_PATH=$path $extra > "$log" 2>&1)
  local rc=$?
  if [ $rc -eq 0 ] && grep -aq '^PCIE4: PASS' "$log" && grep -aq "^${U}-CHK: PASS" "$log"; then echo "PASS $tag seed $seed ($prog $path $extra)"; else echo "FAIL $tag seed $seed rc=$rc ($prog $path $extra) $log"; fi
}
export -f run_one hash
export S OUT FAM U CPUS RUN_TIMEOUT
for tag in $TAGS; do
  [ -x "$S/$tag/obj/Vtb" ] || { echo "no binary for $tag in $S"; exit 2; }
done
res=$OUT/results.txt
: > "$res"
for tag in $TAGS; do
  for seed in $(seq 1 "$N"); do
    while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do wait -n; done
    ( run_one "$tag" "$seed" >> "$res" ) &
  done
done
wait
for tag in $TAGS; do
  p=$(grep -c "^PASS $tag " "$res"); t=$(grep -c " $tag seed " "$res")
  echo "$U SWEEP $tag: $p/$t PASS"
done
grep "^FAIL" "$res" | head -20
[ "$(grep -c '^FAIL' "$res")" = 0 ]
