#!/bin/bash
# rec.sh <tag> <binary> <rundir> "<plusargs>" [event] [period] : IBS (or event) record on CPU 1 with maps + SDBASE of the same run
L=/mnt/ssd/carc-lanes/v9-dlayout; t=$1; B=$2; rd=$3; pa=$4; EV=${5:-ibs_op/cnt_ctl=1/}; P=${6:-20000}
cd $rd
perf record -a -C 1 -e "$EV" -c $P -d -o $L/perf/$t.data -- sleep ${SLP:-14} > $L/perf/$t.log 2>&1 &
PP=$!; echo $PP >> $L/pids; sleep 1
CARC_SD_BASE=1 setarch -R taskset -c 1 $B $pa > /dev/null 2> $L/perf/$t.err &
PID=$!; echo $PID >> $L/pids
sleep 2; cp /proc/$PID/maps $L/perf/$t.maps
wait $PID; wait $PP
grep SDBASE $L/perf/$t.err
