#!/bin/bash
# cen.sh cfg [trst]: build LRM-default model with X census instruments (generation-time knobs) into $B/cen, run the counter test bounded
. /mnt/ssd/carc-lanes/v9-bench/env.sh
cfg=$1; d=${cfg%%:*}; c=${cfg##*:}
export NATIVE_ONLY=1 ONLY_BUILD=1 RTLMETER_COMPAT=0 CARC=$CARGO_TARGET_DIR/release/carcilator CPUS=24-31 SCOPE=carc-lanes.slice SCOPE_MEM=40G
export OD_ROOT=$B/cen CARCILATOR_TARGET_DIR=$B/gt-cen COMB_NBA_BLOCKING=blackparrot CARGO_BUILD_JOBS=4 T_BUILD=2400
export CARC_XCENSUS=1 CARC_XUNIT=1 CARC_XSPEC_STATS=2 CARC_XCL_STATS=1
if [ "$2" = trst ]; then case $d in VeeR-EL2) f=EL2;; VeeR-EH1) f=EH1;; VeeR-EH2) f=EH2;; esac; export FILE_SUBST=tb_top.sv=$B/tbfix/${f}_tb_top.sv; fi
python3 -I $W/tools/bench/rtlmeter_carc.py $cfg
echo "$cfg built $(date +%T)" >> $L/cen.log
