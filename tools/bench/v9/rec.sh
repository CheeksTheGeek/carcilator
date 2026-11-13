#!/bin/bash
# rec.sh cpu D:c test variant(def|ts|ver) secs : perf record -F 999 instructions:u, bounded; data in $L/perf/<D>_<c>.<test>.<v>.data
. /mnt/ssd/carc-lanes/v9-bench/env.sh
cpu=$1; cfg=$2; test=$3; v=$4; secs=${5:-10}
d=${cfg%%:*}; c=${cfg##*:}; WORK=/mnt/bulk/carc-bench/rtlmeter/work
[ $v = ver ] && exe=$WORK/$d/$c/compile-0/obj_dir/Vsim || exe=$B/$([ $v = def ] && echo ${DEFDIR:-def} || echo $v)/$d/$c/nat/Vsim
cdir=$B/$([ $v = ver ] && echo ${DEFDIR:-def} || ([ $v = def ] && echo ${DEFDIR:-def} || echo $v))/$d/$c/$test
plus=$(sed -n '$p' $WORK/$d/$c/execute-0/$test/_execute/cmd | tr ' ' '\n' | grep '^+' | tr '\n' ' ')
mkdir -p $L/perf; out=$L/perf/${d}_$c.$test.$v.data
cd $cdir
timeout -s INT $secs perf record -F 999 -e instructions:u -o $out -- taskset -c $cpu $exe $plus > $L/perf/${d}_$c.$test.$v.log 2>&1
