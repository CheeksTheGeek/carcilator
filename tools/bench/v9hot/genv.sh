#!/bin/bash
# genv.sh VARIANT DESIGN [ENV=V ...] : harness-equivalent native build of DESIGN with bin/carc.VARIANT into m/VARIANT/DESIGN, pool gt-VARIANT
. /mnt/ssd/carc-lanes/v9-c906hot/env.sh
v=$1; d=$2; shift 2
export CARC=$L/bin/carc.$v CARCILATOR_TARGET_DIR=$L/gt-$v CARGO_BUILD_JOBS=4 "$@"
[ -d $CARCILATOR_TARGET_DIR ] || cp -a $L/gt-base $CARCILATOR_TARGET_DIR
mkdir -p $L/m/$v
cd $L
systemd-run --scope -q --slice=carc-lanes.slice -p MemoryMax=24G -p MemorySwapMax=0 -p OOMPolicy=continue taskset -c 4-7,20-23 python3 -I $W/tools/bench/v9hot/gen.py $L/m/$v/$d $d
