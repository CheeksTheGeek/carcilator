#!/bin/bash
# The C pcieVhost under Verilator, every scenario, traced: the reference (G3) for the Rust port.
# Usage: oracle/run_oracle.sh [scenario ...]   (default: every verilog/test/usercode* directory)
# Needs the oracle worktree /root/lab/pcievhost-oracle (detached at the fork's gen6-si head, PVH_TRACE patch in
# verilog/pcieVHost/pcieVHost.v) and VProc at /root/lab/vproc.
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
SRC=${SRC:-/root/lab/pcievhost-oracle}
VT=$SRC/verilog/test
OUT=${OUT:-$HERE/oracle/runs}
mkdir -p $OUT
cd $VT
scen=("$@")
[ ${#scen[@]} -eq 0 ] && scen=($(cd $VT && ls -d usercode* | sort))
for s in "${scen[@]}"; do
  rm -f $SRC/lib/libpcievhost.a $SRC/lib/obj/*.o $VT/libvproc.a $VT/obj/*.o pvh_trace_*.txt
  rm -rf /root/lab/vproc/test/obj $VT/work
  d=$OUT/$s; rm -rf $d; mkdir -p $d
  t0=$(date +%s)
  timeout 900 make -f makefile.verilator USRCDIR=$s USRSIMFLAGS=+define+PVH_TRACE run > $d/log.raw 2>&1
  rc=$?
  sed -E 's/\x1b\[[0-9;]*m//g' $d/log.raw > $d/log.txt && rm -f $d/log.raw
  for n in 0 1; do [ -f pvh_trace_$n.txt ] && zstd -q -19 -f pvh_trace_$n.txt -o $d/trace_$n.txt.zst; done
  fin=$(grep -c '\$finish at' $d/log.txt); sb=$(grep -o 'SCOREBOARD: [A-Z]*' $d/log.txt | head -1)
  echo "$s rc=$rc finish=$fin ${sb:-SCOREBOARD: none} wall=$(( $(date +%s)-t0 ))s" | tee -a $OUT/summary.txt
done
echo ORACLEDONE >> $OUT/summary.txt
