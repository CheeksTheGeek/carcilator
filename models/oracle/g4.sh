#!/bin/bash
# G4: wall time of every scenario, single thread, one pinned core, no tracing, logs to file:
#   C pcieVhost + VProc + Verilator, C as shipped (-O0) and at -O2   vs   Rust pcieVhost + Carcilator (native, default PGO).
# Usage: oracle/g4.sh <out dir> [scenario ...]
# Env: CORE (default 3), CARC (carcilator binary), SIEQ_CAP (seconds for usercodeSiEq, which never finishes; default 120:
#      that one is measured in edges per second from a traced run of SIEQ_CAP seconds on each side).
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
OUT=$1; shift
CORE=${CORE:-3}
SIEQ_CAP=${SIEQ_CAP:-120}
CARC=${CARC:-/mnt/bulk/carc-target/models-bin-9103/release/carcilator}
mkdir -p "$OUT"
scen=("$@")
[ ${#scen[@]} -eq 0 ] && scen=($(cd /root/lab/pcievhost-oracle/verilog/test && ls -d usercode* | sort))

# (ARCHFLAG must be ONE token: the makefile passes it unquoted to a recursive make, which would read "-O2" as its own
# output-sync option. -m64 is the x86-64 default, so -O2 alone is the optimised build.)
# private oracle copy (the makefile finds VProc at ../../../vproc)
O=$OUT/oracle
if [ ! -d $O/pcievhost-oracle ]; then
  mkdir -p $O && cp -r /root/lab/pcievhost-oracle /root/lab/vproc $O/
  # (keeps the oracle tree's PVH_TRACE patch: it is compiled in only under +define+PVH_TRACE, which only the SiEq runs use)
fi
VT=$O/pcievhost-oracle/verilog/test

# Rust + Carcilator testbench (built once; the scenario is a plusarg), and a traced one for SiEq
build_carc() { # dir extra-args...
  local d=$1; shift
  [ -x $d/obj/Vtest ] && return 0
  CARC=$CARC CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/carc-models-g4 timeout 5400 "$HERE/carc/build.sh" $d "$@" > $d.build.log 2>&1
}
mkdir -p $OUT/carc $OUT/carc-trace
build_carc $OUT/carc || { echo "carc build failed"; exit 1; }
build_carc $OUT/carc-trace +define+PVH_TRACE || { echo "carc trace build failed"; exit 1; }

oracle_build() { # scenario optflag tracedefine
  rm -f $O/pcievhost-oracle/lib/libpcievhost.a $O/pcievhost-oracle/lib/obj/*.o $VT/libvproc.a $VT/obj/*.o
  rm -rf $O/vproc/test/obj $VT/work
  (cd $VT && taskset -c 1-3 timeout 1800 make -f makefile.verilator USRCDIR=$1 ARCHFLAG="$2" USRSIMFLAGS="$3" all > /dev/null 2>&1)
}

tsec() { # dir cmd... -> prints the best of 3 wall times in seconds (ns clock)
  local d=$1; shift
  (cd $d && best=0 && for k in 1 2 3; do
     t0=$(date +%s%N); timeout 3600 taskset -c $CORE "$@" > run.log 2>&1; t1=$(date +%s%N)
     dt=$(( t1 - t0 )); { [ $best -eq 0 ] || [ $dt -lt $best ]; } && best=$dt
   done; awk -v n=$best 'BEGIN{printf "%.4f", n/1e9}')
}

edges() { wc -l < $1 2>/dev/null || echo 0; }

printf "%-22s %9s %9s %9s %8s %8s\n" scenario C-O0_s C-O2_s rust_s xO0 xO2 | tee $OUT/g4.txt
for s in "${scen[@]}"; do
  r=$OUT/runs/$s; mkdir -p $r/o0 $r/o2 $r/rs
  for k in o0 o2 rs; do cp -r /root/lab/pcievhost-oracle/verilog/test/hex $r/$k/ 2>/dev/null; done
  if [ $s = usercodeSiEq ]; then
    for k in o0 o2; do
      oracle_build $s "$([ $k = o2 ] && echo -O2 || echo -m64)" +define+PVH_TRACE
      cp $VT/work/Vtest $r/$k/Vtest
      (cd $r/$k && rm -f pvh_trace_*.txt && timeout $SIEQ_CAP taskset -c $CORE ./Vtest > run.log 2>&1)
    done
    (cd $r/rs && rm -f pvh_trace_*.txt && timeout $SIEQ_CAP taskset -c $CORE $OUT/carc-trace/obj/Vtest +PVH_SCENARIO=$s > run.log 2>&1)
    e0=$(edges $r/o0/pvh_trace_0.txt); e2=$(edges $r/o2/pvh_trace_0.txt); er=$(edges $r/rs/pvh_trace_0.txt)
    awk -v s=$s -v a=$e0 -v b=$e2 -v c=$er -v t=$SIEQ_CAP 'BEGIN{printf "%-22s %9s %9s %9s %8.2f %8.2f   (edges/s: %.0f %.0f %.0f in %ds)\n", s, "-", "-", "-", c/a, c/b, a/t, b/t, c/t, t}' | tee -a $OUT/g4.txt
    continue
  fi
  oracle_build $s -m64 ""; cp $VT/work/Vtest $r/o0/Vtest; t0=$(tsec $r/o0 ./Vtest)
  oracle_build $s -O2 ""; cp $VT/work/Vtest $r/o2/Vtest; t2=$(tsec $r/o2 ./Vtest)
  tr=$(tsec $r/rs $OUT/carc/obj/Vtest +PVH_SCENARIO=$s)
  ok=$(grep -ac 'finish' $r/o0/run.log)/$(grep -ac 'finish' $r/o2/run.log)/$(grep -ac 'finish' $r/rs/run.log)
  awk -v s=$s -v a=$t0 -v b=$t2 -v c=$tr -v ok=$ok 'BEGIN{d=(c>0?c:0.005); printf "%-22s %9.3f %9.3f %9.3f %8.1f %8.1f   finish %s\n", s, a, b, c, a/d, b/d, ok}' | tee -a $OUT/g4.txt
done
echo G4DONE >> $OUT/g4.txt
