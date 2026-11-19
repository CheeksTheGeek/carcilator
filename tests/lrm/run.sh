#!/bin/bash
# usage: run.sh <interp|native> <probe.sv> [top]  -- runs one probe, prints the sim output (stdout+stderr), bounded.
# env: CARCILATOR_BIN, WORK (scratch dir), LRM_FLAGS (default --four-state). A probe may have <name>.args (plusargs),
# <name>.flags (compiler flags), <name>.check.py (run on the files the model wrote; its PASS/FAIL lines are appended).
. "$(dirname "$0")/env.sh"
mode=$1; f=$(readlink -f $2); top=${3:-t}
n=$(basename ${f%.sv}); d=$WORK/$mode-$(basename $(dirname $f))-$n; rm -rf $d; mkdir -p $d
flags="${LRM_FLAGS:---four-state -Wno-fatal}"; [ -f ${f%.sv}.flags ] && flags="$flags $(cat ${f%.sv}.flags)"
flags="${flags//@SRC@/$(dirname $f)}"
if [[ "$flags" =~ --top-module\ ([^ ]+) ]]; then top=${BASH_REMATCH[1]}; flags="${flags//--top-module $top/}"; fi
extra=""; for e in c cpp rs; do [ -f ${f%.sv}.$e ] && extra="$extra ${f%.sv}.$e"; done
args=""; [ -f ${f%.sv}.args ] && args=$(cat ${f%.sv}.args)
if [ $mode = interp ]; then
  (cd $d && timeout 120 $CARCILATOR_BIN --interp --binary --top-module $top $flags $f $extra -Mdir obj 2>&1 && timeout 60 ./obj/V${top//./__02e} $args 2>&1)
else
  (cd $d && export CARCILATOR_CODEGEN=native-only CARCILATOR_TARGET_DIR=$WORK/rtpool
   timeout 900 $CARCILATOR_BIN --binary --top-module $top $flags $f $extra -Mdir obj 2>&1 && timeout 60 ./obj/V${top//./__02e} $args 2>&1)
fi
[ -f ${f%.sv}.check.py ] && python3 -I ${f%.sv}.check.py $d/*.vcd
exit 0
