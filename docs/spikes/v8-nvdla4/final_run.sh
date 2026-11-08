#!/bin/bash
# gnet / anet: base exe (switches off), new exe (on) and Verilator, concurrently on three CPUs of one window; 2 rounds
L=/mnt/ssd/carc-lanes/v8-nvdla4
W=/mnt/bulk/carc-bench/rtlmeter/work/NVDLA/default
VL=$W/compile-0/obj_dir/Vsim
mkdir -p $L/fin
for t in gnet anet; do
  for v in base new vl; do
    d=$L/fin/dir/$v/$t
    mkdir -p $d; for e in $(ls $W/execute-0/$t | grep -v '^_'); do cp -L $W/execute-0/$t/$e $d/$e; done
  done
  plus=$(python3 -I -c "import shlex,sys; print(' '.join(a for a in shlex.split(open(sys.argv[1]).read().splitlines()[-1])[2:] if a.startswith('+')))" $W/execute-0/$t/_execute/cmd)
  for r in 1 2; do
    ( cd $L/fin/dir/base/$t; perf stat -x, -o $L/fin/$t.base.$r.stat -e instructions:u,cycles:u /usr/bin/time -o $L/fin/$t.base.$r.time -f "%e %U %S %M" taskset -c 27 $L/od/B/NVDLA/default/nat/Vsim $plus > $L/fin/$t.base.$r.out 2>&1 ) &
    ( cd $L/fin/dir/new/$t; perf stat -x, -o $L/fin/$t.new.$r.stat -e instructions:u,cycles:u /usr/bin/time -o $L/fin/$t.new.$r.time -f "%e %U %S %M" taskset -c 28 $L/od/N/NVDLA/default/nat/Vsim $plus > $L/fin/$t.new.$r.out 2>&1 ) &
    ( cd $L/fin/dir/vl/$t; perf stat -x, -o $L/fin/$t.vl.$r.stat -e instructions:u,cycles:u /usr/bin/time -o $L/fin/$t.vl.$r.time -f "%e %U %S %M" taskset -c 26 $VL $plus > $L/fin/$t.vl.$r.out 2>&1 ) &
    wait
    echo "$t round $r: base $(cat $L/fin/$t.base.$r.time) | new $(cat $L/fin/$t.new.$r.time) | vl $(cat $L/fin/$t.vl.$r.time)" >> $L/fin/runs.log
  done
done
echo done > $L/fin.done
