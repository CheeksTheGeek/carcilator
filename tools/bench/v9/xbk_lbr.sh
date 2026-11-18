#!/bin/bash
# lbr.sh TAG : LBR executed-bytes + shapes for model b/TAG (CARC_DEBUG_LINES=1 build)
set -u
. /mnt/ssd/carc-lanes/v9-xbk/env.sh
t=$1; D=$L/m/lbr-$t; mkdir -p $D; cd $D
W0=/mnt/bulk/carc-bench/rtlmeter/work/Vortex/mini/execute-0/${T:-saxpy}
for f in $W0/*; do [ -f "$f" ] && cp -f "$f" .; done
EXE=$B/$t/Vortex/mini/nat/Vsim
CARC_NO_HUGE_TEXT=1 timeout 500 taskset -c 7 perf record -j any,u -e ex_ret_brn_tkn:u -c 10007 -o d.data setarch -R $EXE +verilator+quiet +iterations=1 > run.out 2>&1
timeout 500 python3 -I $W/tools/bench/v9/codeden.py d.data $EXE d.pkl
python3 -I -c "
import pickle
R=pickle.load(open('d.pkl','rb'))
open('addrs.txt','w').write('\n'.join('0x%x'%r[1] for r in R)+'\n')"
timeout 500 /mnt/bulk/toolchains/llvm-22/bin/llvm-symbolizer --obj=$EXE --inlining --functions=none < addrs.txt > sym.txt 2>/dev/null
timeout 300 python3 -I $W/tools/bench/v9/codeden_shapes.py d.pkl sym.txt $B/$t/Vortex/mini/nat/.Vsim_rsn/c/ > shapes.txt
cat shapes.txt
