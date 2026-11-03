#!/bin/bash
# expf.sh <name> <tag> : rebuild nat-<name>'s generated crate unchanged with different cargo/rustc flags given in env (RUSTFLAGS, CARGO_PROFILE_RELEASE_*)
N=$1; X=$2; P=/mnt/bulk/carc-scratch-ia/prof
rm -rf $P/exp-$N-$X; cp -r $P/nat-$N/nat/.Vsim_rsn $P/exp-$N-$X
cd $P/exp-$N-$X && export CARGO_TARGET_DIR=/mnt/bulk/carc-target/v8-prof/exp-$N-$X TMPDIR=/mnt/bulk/carc-tmp/v8-prof CARGO_BUILD_JOBS=8 && /usr/bin/time -f "build wall %e s" systemd-run --scope -q --slice=carc-lanes.slice -p MemorySwapMax=0 -p MemoryMax=16G -p OOMPolicy=continue taskset -c 0-15 cargo build --release 2>&1 | grep -E "^error|build wall" | head
ls $CARGO_TARGET_DIR/release/n_top_*[0-9a-f]
