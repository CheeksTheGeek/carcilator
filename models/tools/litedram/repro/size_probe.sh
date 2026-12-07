#!/bin/bash
# usage: size_probe.sh <repro-name> <tag> <N> [files...]
#   Runs Carcilator on <repro-name>.sv (a bench with parameter N, passed as -GN=<N>) only until the generated Rust crate
#   exists, prints its size, then kills the carcilator it started (and its children) by PID. For finding F3:
#     size_probe.sh f3_size_odelaye3 od1 1  $U/ODELAYE3.v $U/glbl.v      ->  ~0.39 MB
#     size_probe.sh f3_size_odelaye3 od16 16 $U/ODELAYE3.v $U/glbl.v     ->  ~5.8 MB
#   ($U = a patched unisim directory from patch_unisims.sh.)
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${OUT:-/mnt/bulk/carc-scratch-models/litedram/repro-out}
tb=$1; tag=$2; N=$3; shift 3
export TMPDIR=/mnt/ssd/carc-ia/x1/tmp CARCILATOR_CODEGEN=native CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/litedram-3}
mkdir -p "$OUT"; cd "$OUT" || exit 1
rm -rf p_$tag; mkdir p_$tag; cd p_$tag
taskset -c "${CORES:-1-2}" timeout 200 /mnt/bulk/carc-target/models-bin-e97c/release/carcilator --binary --build --no-self-profile \
  -Mdir obj --top-module tb -GN=$N -Wno-fatal "$HERE/$tb.sv" "$@" > c.log 2>&1 &
P=$!
for i in $(seq 1 60); do [ -f obj/.Vtb_rsn/c/n_top/src/main.rs ] && break; sleep 2; done
sleep 3
ls -la obj/.Vtb_rsn/c/n_top/src/main.rs 2>&1 | awk '{print "main.rs bytes:", $5}'
grep -E "^%Error" c.log | head -3
desc() { for c in $(pgrep -P $1); do desc $c; echo $c; done; }
D=$(desc $P); kill $P $D 2>/dev/null
