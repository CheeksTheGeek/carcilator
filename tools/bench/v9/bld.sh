#!/bin/bash
# bld.sh <variant: def|ts> cfg... : build native models only (ONLY_BUILD) for the variant
. /mnt/ssd/carc-lanes/v9-bench/env.sh
v=$1; shift
[ $v = def ] && cm=${DEFCM:-0} || cm=two-state
export NATIVE_ONLY=1 ONLY_BUILD=1 RTLMETER_COMPAT=$cm CARC=$CARGO_TARGET_DIR/release/carcilator CPUS=24-31 SCOPE=carc-lanes.slice SCOPE_MEM=40G
export OD_ROOT=$B/$v CARCILATOR_TARGET_DIR=$B/gt-$v COMB_NBA_BLOCKING=blackparrot CARGO_BUILD_JOBS=4 T_BUILD=2400
for c in "$@"; do python3 -I $W/tools/bench/rtlmeter_carc.py $c; echo "$c done $(date +%T)" >> $L/bld.$v.log; done
touch $L/bld.$v.done.$$
