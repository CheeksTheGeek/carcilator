#!/bin/bash
# usage: size_probe.sh <tb.sv> <tag> <N> files...   : run carcilator until main.rs is generated, report size, kill rustc by pid
cd /mnt/bulk/carc-scratch-models/litedram/repro || exit 1
tb=$1; tag=$2; N=$3; shift 3
export TMPDIR=/mnt/ssd/carc-ia/x1/tmp CARCILATOR_CODEGEN=native CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/litedram-3
rm -rf p_$tag; mkdir p_$tag; cd p_$tag
taskset -c 13-14 timeout 200 /mnt/bulk/carc-target/models-bin-e97c/release/carcilator --binary --build --no-self-profile -Mdir obj --top-module tb -GN=$N -Wno-fatal ../$tb "$@" > c.log 2>&1 &
P=$!
for i in $(seq 1 60); do [ -f obj/.Vtb_rsn/c/n_top/src/main.rs ] && break; sleep 2; done
sleep 3
ls -la obj/.Vtb_rsn/c/n_top/src/main.rs 2>&1 | awk '{print "main.rs bytes:", $5}'
grep -E "^%Error" c.log | head -3
desc() { for c in $(pgrep -P $1); do desc $c; echo $c; done; }
D=$(desc $P); kill $P $D 2>/dev/null
