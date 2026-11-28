#!/bin/bash
# The 16- and 32-bit PIPE data paths on the Carcilator build: the 8-bit SystemVerilog MAC behind rtl/pipe_ref/pipe_width_adapter.sv trains
# to L0 at 2.5 GT/s, speed-changes to 5.0 GT/s, writes and reads memory behind the PHY, with the PIPE checker clean; and the symbols the
# foreign module carried on each byte position of the word are counted (a byte position above 0 that stayed at zero never carried one).
# Usage: tools/pipe/run_widths.sh [out root]       (default /mnt/bulk/carc-scratch-models/pipe/widths)
# Env: CPUS (default 2-3), PIPE_TARGET_ROOT, TMPDIR, CARC, CARC_SRC as in build.sh; RUN_TIMEOUT (per run, default 600 s).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
ROOT=${1:-/mnt/bulk/carc-scratch-models/pipe/widths}
CPUS=${CPUS:-2-3}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
mkdir -p "$ROOT"
fail=0
for cfg in "16 in" "32 in" "32 out"; do
  set -- $cfg
  w=$1; mode=$2
  dir="$ROOT/w${w}_$mode"
  if [ -z "${SKIP_BUILD:-}" ]; then
    PIPE_WIDTH=$w CPUS=$CPUS "$HERE/tools/pipe/build.sh" "$dir" 1 "$mode" > "$dir.build.log" 2>&1 || { echo "FAIL  build w$w $mode (see $dir.build.log)"; fail=$((fail + 1)); continue; }
  fi
  log="$dir/run.log"
  (cd "$dir" && taskset -c "$CPUS" timeout "$RUN_TIMEOUT" ./obj/Vtb > "$log" 2>&1)
  pass=$(grep -c "^PIPE E2E PASS: $w-bit data path, L0 at rate 1" "$log")
  viol=$(grep -c "PIPE VIOLATION" "$log")
  bytes=$(grep -m1 "^pcie-pipe: bytes" "$log")
  # tx_sym=[a, b, c, d] ...: every byte position of the word must have carried transmitted and received symbols and some K character
  ok=$(printf '%s\n' "$bytes" | python3 -I -c '
import re, sys
w = int(sys.argv[1]) // 8
t = sys.stdin.read()
m = {k: [int(x) for x in v.split(",")] for k, v in re.findall(r"(\w+)=\[([0-9, ]+)\]", t)}
good = len(m) == 4 and all(m[k][p] > 100 for k in ("tx_sym", "rx_sym") for p in range(w)) and all(m[k][p] > 0 for k in ("tx_k", "rx_k") for p in range(w)) and all(m[k][p] == 0 for k in m for p in range(w, 4))
print("yes" if good else "no")
' "$w")
  if [ "$pass" = 1 ] && [ "$viol" = 0 ] && [ "$ok" = yes ]; then
    echo "PASS  $w-bit ($mode): $(grep -m1 '^PIPE E2E PASS' "$log" | cut -c1-150); $bytes"
  else
    echo "FAIL  $w-bit ($mode): pass=$pass violations=$viol bytes-ok=$ok  $bytes"; fail=$((fail + 1))
  fi
done
echo "width runs: $fail failure(s)"
exit $((fail > 0))
