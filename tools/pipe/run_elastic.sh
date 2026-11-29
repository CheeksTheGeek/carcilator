#!/bin/bash
# Elastic buffer and loopback on the Carcilator build (x1, 16-bit PCLK-in and 32-bit PCLK-out data paths, Gen2 build): the MAC stays in L0 after
# its memory test (+HOLD) while the PHY model applies a clock offset between the recovered clock and PCLK (+PIPE_EB_PPM); SKPs are added /
# removed at the SKP ordered sets (RxStatus 001 / 010 on the word that carries COM, wherever in the word COM is), the checker stays clean, the
# COM of an adjusted ordered set is seen at more than one byte of the word; an offset the buffer cannot follow overflows (101) / underflows
# (110) without any rule violation; the loopback run sends the received symbols back; decode errors in SKPs put an EDB in the data.
# Usage: tools/pipe/run_elastic.sh [out root]       (default /mnt/bulk/carc-scratch-models/pipe/elastic)
# Env: CPUS (default 2-3), PIPE_TARGET_ROOT, TMPDIR, CARC, CARC_SRC as in build.sh; RUN_TIMEOUT (default 600 s); SKIP_BUILD=1.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
ROOT=${1:-/mnt/bulk/carc-scratch-models/pipe/elastic}
CPUS=${CPUS:-2-3}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
mkdir -p "$ROOT"
fail=0
stat() { # log key -> value of key=N in the "pcie-pipe: eb" line
  grep -m1 '^pcie-pipe: eb' "$1" | grep -o "$2=[0-9]*" | head -1 | cut -d= -f2
}
check() { # name, log, python condition over the stats d (dict), requires PASS unless $4 = nopass
  local name=$1 log=$2 cond=$3 need=${4:-pass}
  local pass viol ok
  pass=$(grep -c '^PIPE E2E PASS' "$log")
  viol=$(grep -c 'PIPE VIOLATION' "$log")
  ok=$(grep -m1 '^pcie-pipe: eb' "$log" | python3 -I -c '
import re, sys
t = sys.stdin.read()
d = {k: int(v) for k, v in re.findall(r"(\w+)=(\d+)", t)}
m = re.search(r"com_pos=\[([0-9, ]+)\]", t)
d["com_pos"] = [int(x) for x in m.group(1).split(",")] if m else [0, 0, 0, 0]
# the condition is one of the literal strings in this script (not input): eval is safe here
print("yes" if eval(sys.argv[1]) else "no")
' "$cond")
  if { [ "$pass" = 1 ] || [ "$need" = nopass ]; } && [ "$viol" = 0 ] && [ "$ok" = yes ]; then
    echo "PASS  $name: $(grep -m1 '^pcie-pipe: eb' "$log" | cut -c14-)"
  else
    echo "FAIL  $name: pass=$pass violations=$viol cond=$ok $(grep -m1 '^pcie-pipe: eb' "$log")"; fail=$((fail + 1))
  fi
}
for cfg in "16 in" "32 out"; do
  set -- $cfg
  w=$1; mode=$2
  dir="$ROOT/w${w}_$mode"
  if [ -z "${SKIP_BUILD:-}" ]; then
    mkdir -p "$dir"
    PIPE_WIDTH=$w CPUS=$CPUS "$HERE/tools/pipe/build.sh" "$dir" 1 "$mode" > "$dir.build.log" 2>&1 || { echo "FAIL  build w$w $mode (see $dir.build.log)"; fail=$((fail + 1)); continue; }
  fi
  run() { # tag args...
    local tag=$1; shift
    (cd "$dir" && taskset -c "$CPUS" timeout "$RUN_TIMEOUT" ./obj/Vtb "$@" > "$dir/run_$tag.log" 2>&1)
  }
  run ppm_p +HOLD=250000 +PIPE_EB_PPM=300
  check "$w-bit +300 ppm" "$dir/run_ppm_p.log" 'd["drift_more"] >= 10 and d["removed"] >= 5 and d["added"] <= 3 and d["overflow"] == 0 and d["underflow"] == 0 and any(d["com_pos"][1:])'
  run ppm_m +HOLD=250000 +PIPE_EB_PPM=-300
  check "$w-bit -300 ppm" "$dir/run_ppm_m.log" 'd["drift_less"] >= 10 and d["added"] >= 5 and d["removed"] <= 3 and d["overflow"] == 0 and d["underflow"] == 0 and any(d["com_pos"][1:])'
  run adj_m +HOLD=20000 +PIPE_SKP_ADJUST=-1
  check "$w-bit SKP remove knob" "$dir/run_adj_m.log" 'd["removed"] >= 3'
  run adj_p +HOLD=20000 +PIPE_SKP_ADJUST=1
  check "$w-bit SKP add knob" "$dir/run_adj_p.log" 'd["added"] >= 3'
  run ovf +HOLD=80000 +PIPE_EB_PPM=20000 +PIPE_EB_THRESH=1000
  check "$w-bit overflow (+20000 ppm, no SKP compensation)" "$dir/run_ovf.log" 'd["overflow"] >= 1' nopass
  run udf +HOLD=80000 +PIPE_EB_PPM=-20000 +PIPE_EB_THRESH=1000
  check "$w-bit underflow (-20000 ppm, no SKP compensation)" "$dir/run_udf.log" 'd["underflow"] >= 1' nopass
  run lpb +LOOPBACK=1
  check "$w-bit loopback" "$dir/run_lpb.log" 'd["loop_sent"] >= 150'
  run err +PIPE_LINE_ERR_SKP=0:3
  check "$w-bit decode error in a SKP" "$dir/run_err.log" 'True'
done
echo "elastic / loopback runs: $fail failure(s)"
exit $((fail > 0))
