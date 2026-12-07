#!/bin/bash
# The extra (beyond-the-fork) scenarios under oracle/extra-scenarios/, run on the C pcieVhost + Verilator exactly as
# run_oracle.sh runs the fork's own, in a PRIVATE copy of the oracle and VProc (the shared trees are never touched).
# Usage: oracle/run_extra.sh [scenario ...]    (default: every directory of oracle/extra-scenarios)
# Env:   SCR  scratch dir that holds the private copy (default /mnt/bulk/carc-scratch-models/gen7)
#        OUT  where the golden runs go (default /root/lab/carc-models/oracle/runs, gitignored; g3.sh reads it)
# Any oracle/extra-scenarios/patches/*.patch is applied (patch -p1, in the private pcievhost-oracle copy only).
set -u
HERE=$(cd "$(dirname "$0")/.." && pwd)
SCR=${SCR:-/mnt/bulk/carc-scratch-models/gen7}
OUT=${OUT:-/root/lab/carc-models/oracle/runs}
SRC=$SCR/pcievhost-oracle
VT=$SRC/verilog/test
mkdir -p "$SCR" "$OUT"
if [ ! -d "$SRC" ]; then
  cp -r /root/lab/pcievhost-oracle /root/lab/vproc "$SCR/" || exit 1
  for p in "$HERE"/oracle/extra-scenarios/patches/*.patch; do
    [ -f "$p" ] && (cd "$SRC" && patch -p1 < "$p") || true
  done
fi
cd "$VT" || exit 1
scen=("$@")
[ ${#scen[@]} -eq 0 ] && scen=($(cd "$HERE/oracle/extra-scenarios" && ls -d usercode* | sort))
for s in "${scen[@]}"; do
  rm -rf "$VT/$s"; cp -r "$HERE/oracle/extra-scenarios/$s" "$VT/$s"
  rm -f $SRC/lib/libpcievhost.a $SRC/lib/obj/*.o $VT/libvproc.a $VT/obj/*.o pvh_trace_*.txt
  rm -rf "$SCR/vproc/test/obj" $VT/work
  d=$OUT/$s; rm -rf "$d"; mkdir -p "$d"
  t0=$(date +%s)
  timeout ${ORACLE_TIMEOUT:-900} make -f makefile.verilator USRCDIR=$s USRSIMFLAGS=+define+PVH_TRACE run > "$d/log.raw" 2>&1
  rc=$?
  sed -E 's/\x1b\[[0-9;]*m//g' "$d/log.raw" > "$d/log.txt" && rm -f "$d/log.raw"
  for n in 0 1; do [ -f pvh_trace_$n.txt ] && zstd -q -19 -f pvh_trace_$n.txt -o "$d/trace_$n.txt.zst"; done
  fin=$(grep -c '\$finish at' "$d/log.txt"); sb=$(grep -o 'SCOREBOARD: [A-Z]*' "$d/log.txt" | head -1)
  echo "$s rc=$rc finish=$fin ${sb:-SCOREBOARD: none} wall=$(( $(date +%s)-t0 ))s" | tee -a "$OUT/summary.txt"
done
echo EXTRADONE >> "$OUT/summary.txt"
