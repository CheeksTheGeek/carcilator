#!/bin/bash
# prof.sh TAG OURSEXE : stat sets A,B,C for ours (CPU 7) and Verilator (CPU 8) simultaneously, iterations=1
L=/mnt/ssd/carc-lanes/v8-vx2; cd $L/od/B/Vortex/mini/sgemm
VS=/mnt/bulk/carc-bench/rtlmeter/work/Vortex/mini/compile-0/obj_dir/Vsim
T=$1; OURS=$2; PL="+verilator+quiet ${PLUS:-+iterations=1}"
A=cycles:u,instructions:u,ex_no_retire.load_not_complete:u,ex_no_retire.not_complete:u,ex_no_retire.empty:u,de_no_dispatch_per_slot.backend_stalls:u,de_no_dispatch_per_slot.no_ops_from_frontend:u
B=cycles:u,instructions:u,ic_tag_hit_miss.instruction_cache_miss:u,l2_cache_req_stat.ic_fill_miss:u,ls_dmnd_fills_from_sys.local_ccx:u,ls_dmnd_fills_from_sys.dram_io_near:u,ls_dmnd_fills_from_sys.dram_io_far:u,ls_l1_d_tlb_miss.all:u
C=cycles:u,instructions:u,ex_ret_brn_misp:u,ex_ret_ind_brch_instr:u,de_src_op_disp.decoder:u,de_src_op_disp.op_cache:u,ic_cache_fill_sys:u
for s in A B C; do ev=${!s}
 perf stat -x, -o $L/prof/$T.ours.$s -e $ev taskset -c 7 $OURS $PL > /dev/null 2>&1 &
 perf stat -x, -o $L/prof/$T.ver.$s -e $ev taskset -c 8 $VS $PL > /dev/null 2>&1 &
 wait
done
echo done > $L/prof/$T.done
