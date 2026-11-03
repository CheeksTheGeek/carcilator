#!/bin/bash
# gen.sh <e902|el2> -> prof/nat-<name>/Vsim built with frame pointers + debuginfo
N=$1; L=${L:-/mnt/bulk/carc-tmp/v5-perf4}
export CARGO_TARGET_DIR=/mnt/bulk/carc-target/v8-prof TMPDIR=/mnt/bulk/carc-tmp/v8-prof CARGO_BUILD_JOBS=8
export CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/v8-prof/rtpool-fp RUSTFLAGS="-C force-frame-pointers=yes"
export CARGO_PROFILE_RELEASE_DEBUG=${DBG:-line-tables-only} CARCILATOR_CODEGEN=native-only CARC_SCHED_DEBUG=1 CARC_SCHED_WHY=1 CARC_DYN_LOG=1
BIN=/mnt/bulk/carc-target/v8-prof/release/carcilator
D=/mnt/bulk/carc-scratch-ia/prof/nat-$N; rm -rf $D; mkdir -p $D
cd $L/$N && systemd-run --scope -q --slice=carc-lanes.slice -p MemorySwapMax=0 -p MemoryMax=16G -p OOMPolicy=continue taskset -c 0-15 /usr/bin/time -f "gen+build wall %e s" -o $D/gen-time.txt $BIN --binary --Mdir $D/nat $(cat args.txt) > $D/gen.log 2>&1
echo rc=$? >> $D/gen-time.txt
