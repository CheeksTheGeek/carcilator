#!/bin/bash
L=/mnt/ssd/carc-lanes/v8-nvdla5
W=/mnt/bulk/carc-bench/rtlmeter/work/NVDLA/default
VL=$W/compile-0/obj_dir/Vsim
NEW=/mnt/ssd/carc-lanes/v8-nvdla4/od/N/NVDLA/default/nat/Vsim
t=anet
plus=$(python3 -I -c "import shlex,sys; print(' '.join(a for a in shlex.split(open(sys.argv[1]).read().splitlines()[-1])[2:] if a.startswith('+')))" $W/execute-0/$t/_execute/cmd)
for v in new vl; do d=$L/prof/dir/$v; mkdir -p $d; for e in $(ls $W/execute-0/$t | grep -v '^_'); do cp -L $W/execute-0/$t/$e $d/$e; done; done
A=cycles:u,instructions:u,ex_no_retire.load_not_complete:u,ex_no_retire.not_complete:u,ex_no_retire.empty:u,de_no_dispatch_per_slot.backend_stalls:u,de_no_dispatch_per_slot.no_ops_from_frontend:u
B=cycles:u,instructions:u,ls_dmnd_fills_from_sys.local_l2:u,ls_dmnd_fills_from_sys.local_ccx:u,ls_dmnd_fills_from_sys.near_cache:u,ls_dmnd_fills_from_sys.far_cache:u,ls_dmnd_fills_from_sys.dram_io_near:u,ls_dmnd_fills_from_sys.dram_io_far:u
C=cycles:u,instructions:u,ls_l1_d_tlb_miss.all:u,ls_l1_d_tlb_miss.all_l2_miss:u,l2_cache_req_stat.ic_dc_miss_in_l2:u,ic_tag_hit_miss.instruction_cache_miss:u,l2_cache_req_stat.ic_fill_miss:u,l2_cache_req_stat.dc_access_in_l2:u
for s in A B C; do
  ev=${!s}
  ( cd $L/prof/dir/new; /usr/bin/time -o $L/prof/new.$s.time -f "%e %U %M" perf stat -x, -o $L/prof/new.$s.stat -e $ev taskset -c 27 $NEW $plus > $L/prof/new.$s.out 2>&1 ) &
  ( cd $L/prof/dir/vl; /usr/bin/time -o $L/prof/vl.$s.time -f "%e %U %M" perf stat -x, -o $L/prof/vl.$s.stat -e $ev taskset -c 26 $VL $plus > $L/prof/vl.$s.out 2>&1 ) &
  wait
done
echo done > $L/prof/done
