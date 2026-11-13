#!/bin/bash
. /mnt/ssd/carc-lanes/v9-bench/env.sh
# cen_all.sh cpu "cfg:test[:trst]" ... : build with census knobs, run test with +iterations=1, store $B/cen/<D>_<c>.out
cpu=$1; shift
for spec in "$@"; do
 IFS=: read d1 c1 t tr <<< "$spec"; cfg=$d1:$c1
 $L/cen.sh $cfg $tr > $L/cen.$d1.$c1.build 2>&1
 plus=$(sed -n '$p' /mnt/bulk/carc-bench/rtlmeter/work/$d1/$c1/execute-0/$t/_execute/cmd | tr ' ' '\n' | grep '^+' | sed 's/^+iterations=.*/+iterations=1/' | tr '\n' ' ')
 cd $B/cen/$d1/$c1/$t && timeout 1200 taskset -c $cpu ../nat/Vsim $plus > $B/cen/${d1}_$c1.out 2>&1; echo "$cfg run rc=$? $(date +%T)" >> $L/cen.log
done
