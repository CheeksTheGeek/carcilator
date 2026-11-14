#!/bin/bash
# bld.sh VARIANT D:c   (harness build, native only, LRM default)
. /mnt/ssd/carc-lanes/v9-c906hot/env.sh
v=$1; c=$2; d=${c%%:*}
export NATIVE_ONLY=1 ONLY_BUILD=1 RTLMETER_COMPAT=0 CARC=$CARGO_TARGET_DIR/release/carcilator CPUS=4-7,20-23 SCOPE=carc-lanes.slice SCOPE_MEM=24G
export OD_ROOT=$L/m/$v CARCILATOR_TARGET_DIR=$L/gt-$v COMB_NBA_BLOCKING=blackparrot CARGO_BUILD_JOBS=4 T_BUILD=2400
mkdir -p $OD_ROOT
case $d in VeeR-EL2) f=EL2;; VeeR-EH2) f=EH2;; esac
if [ -n "$f" ]; then export FILE_SUBST=tb_top.sv=$W/tools/bench/v9/${f}_tb_top.sv; fi
taskset -c 4-7,20-23 python3 -I $W/tools/bench/rtlmeter_carc.py $c
echo "$c $v done $(date +%T)" >> $L/bld.log
