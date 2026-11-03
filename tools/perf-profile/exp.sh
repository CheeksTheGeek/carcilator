#!/bin/bash
# exp.sh <name> <exp> : copy nat-<name> generated crate to exp-<name>-<exp>, apply python edit <exp>.py, build
N=$1; X=$2; P=/mnt/bulk/carc-scratch-ia/prof
rm -rf $P/exp-$N-$X; cp -r $P/nat-$N/nat/.Vsim_rsn $P/exp-$N-$X
python3 $P/edits/$X.py $P/exp-$N-$X/c/n_top/src/main.rs || exit 1
cd $P/exp-$N-$X && export CARGO_TARGET_DIR=/mnt/bulk/carc-target/v8-prof/exp-$N-$X TMPDIR=/mnt/bulk/carc-tmp/v8-prof CARGO_BUILD_JOBS=8 RUSTFLAGS="-C force-frame-pointers=yes" && systemd-run --scope -q --slice=carc-lanes.slice -p MemorySwapMax=0 -p MemoryMax=16G -p OOMPolicy=continue taskset -c 0-15 cargo build --release 2>&1 | grep -E "^error" | head
ls $CARGO_TARGET_DIR/release/n_top_*[0-9a-f]
