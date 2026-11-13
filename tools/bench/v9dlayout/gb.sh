#!/bin/bash
# gb.sh <gen dir> <tag>: build the generated crate in place (free: not a harness build)
. /mnt/ssd/carc-lanes/v9-dlayout/env.sh
python3 -I $L/patch_sd.py $1
export CARGO_TARGET_DIR=$L/gtarget-$2
export RUSTFLAGS="-C relro-level=partial -C llvm-args=-enable-ext-tsp-block-placement=true $XRF"
export RUST_MIN_STACK=1073741824
cb cargo build --offline --release -p n_top --manifest-path $1/Cargo.toml > $L/bg_$2.log 2>&1
echo "exit $?" >> $L/bg_$2.log
touch $L/bg_$2.done
