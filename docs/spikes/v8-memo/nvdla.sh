#!/bin/bash
# 3 rounds x (gnet, anet): v8-nvdla4 binary, v8-nvdla5 (bed6383) binary, this lane's binary and Verilator, run at the same time on CPUs 22-25
L=/mnt/ssd/carc-lanes/v8-memo
W=/mnt/bulk/carc-bench/rtlmeter/work/NVDLA/default
declare -A BIN=( [v4]=/mnt/ssd/carc-lanes/v8-nvdla4/od/N/NVDLA/default/nat/Vsim [v5]=/mnt/ssd/carc-lanes/v8-nvdla5/od/N/NVDLA/default/nat/Vsim [memo]=$L/od/N/NVDLA/default/nat/Vsim [vl]=$W/compile-0/obj_dir/Vsim )
declare -A CPU=( [v4]=22 [v5]=23 [memo]=24 [vl]=25 )
for t in gnet anet; do
  plus=$(python3 -I -c "import shlex,sys; print(' '.join(a for a in shlex.split(open(sys.argv[1]).read().splitlines()[-1])[2:] if a.startswith('+')))" $W/execute-0/$t/_execute/cmd)
  for v in v4 v5 memo vl; do d=$L/nv/$t/$v; mkdir -p $d; for e in $(ls $W/execute-0/$t | grep -v '^_'); do cp -L $W/execute-0/$t/$e $d/$e; done; done
  for r in 1 2 3; do
    for v in v4 v5 memo vl; do
      ( cd $L/nv/$t/$v; perf stat -x, -o $L/nv/$t.$v.$r.stat -e instructions:u,cycles:u taskset -c ${CPU[$v]} ${BIN[$v]} $plus > $L/nv/$t.$v.$r.out 2>&1 ) &
    done
    wait
  done
done
echo done > $L/nv/done
