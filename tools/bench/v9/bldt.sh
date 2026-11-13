#!/bin/bash
# bldt.sh : LRM-default builds of EL2/EH1/EH2 with a TRST-pulse testbench copy (variant dir 'trst')
. /mnt/ssd/carc-lanes/v9-bench/env.sh
export NATIVE_ONLY=1 ONLY_BUILD=1 RTLMETER_COMPAT=0 CARC=$CARGO_TARGET_DIR/release/carcilator CPUS=24-31 SCOPE=carc-lanes.slice SCOPE_MEM=40G
export OD_ROOT=$B/trst CARCILATOR_TARGET_DIR=$B/gt-trst COMB_NBA_BLOCKING=blackparrot CARGO_BUILD_JOBS=4 T_BUILD=2400
for c in "$@"; do d=${c%%:*}; case $d in VeeR-EL2) f=EL2;; VeeR-EH1) f=EH1;; VeeR-EH2) f=EH2;; esac
 FILE_SUBST=tb_top.sv=$B/tbfix/${f}_tb_top.sv python3 -I $W/tools/bench/rtlmeter_carc.py $c; echo "$c done $(date +%T)" >> $L/bld.trst.log; done
