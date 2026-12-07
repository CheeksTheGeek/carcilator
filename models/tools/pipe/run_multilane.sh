#!/bin/bash
# Multi-lane traffic on the Carcilator build: the SystemVerilog MAC at x4 and x8, 8 / 16 / 32-bit data paths, Gen1 (build with max rate 0:
# L0 and the memory write / read at 2.5 GT/s) and Gen2 (max rate 1: L0 at 2.5 GT/s, speed change, memory write / read at 5.0 GT/s), the PIPE
# checker watching every lane. Per build: a clean run; a run with lane-to-lane skew (the MAC must de-skew on COM: the PASS line prints the
# per-lane depth it measured); a run with skew and swapped lanes (the MAC must write RxPolarity on exactly those lanes through their own
# message buses); on the Gen2 builds the per-lane fault matrix on a non-zero lane (run_faults.sh with FAULT_LANE).
# Usage: tools/pipe/run_multilane.sh [out root]       (default /mnt/bulk/carc-scratch-models/pipe/multilane)
# Env: CPUS (default 2-3), PIPE_TARGET_ROOT, TMPDIR, CARC, CARC_SRC as in build.sh; RUN_TIMEOUT (per run, default 600 s); SKIP_BUILD=1 reuse
#      the builds; LANES / WIDTHS / RATES to restrict ("4 8" / "8 16 32" / "0 1"); NO_FAULTS=1 skips the fault matrix.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
ROOT=${1:-/mnt/bulk/carc-scratch-models/pipe/multilane}
CPUS=${CPUS:-2-3}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
mkdir -p "$ROOT"
fail=0
skew_of() { case $1 in 4) echo "0,1,2,3";; 8) echo "0,1,2,3,4,2,0,4";; *) echo "0";; esac; }
inv_of() { case $1 in 4) echo 6;; 8) echo 165;; *) echo 0;; esac; }       # 0110 / 10100101
for lanes in ${LANES:-4 8}; do
  for w in ${WIDTHS:-8 16 32}; do
    for maxr in ${RATES:-0 1}; do
      mode=in
      [ "$w" = 32 ] && mode=out
      dir="$ROOT/x${lanes}_w${w}_g$((maxr + 1))"
      if [ -z "${SKIP_BUILD:-}" ]; then
        mkdir -p "$dir"
        PIPE_LANES=$lanes PIPE_WIDTH=$w CPUS=$CPUS "$HERE/tools/pipe/build.sh" "$dir" "$maxr" "$mode" > "$dir.build.log" 2>&1 || { echo "FAIL  build x$lanes w$w gen$((maxr + 1)) (see $dir.build.log)"; fail=$((fail + 1)); continue; }
      fi
      skew=$(skew_of "$lanes"); inv=$(inv_of "$lanes")
      for variant in clean skew polarity; do
        case $variant in
          clean) args="";;
          skew) args="+PIPE_LANE_SKEW=$skew +EXPECT_SKEW=1";;
          polarity) args="+PIPE_LANE_SKEW=$skew +EXPECT_SKEW=1 +PIPE_RX_INVERT=$inv";;
        esac
        log="$dir/run_$variant.log"
        (cd "$dir" && taskset -c "$CPUS" timeout "$RUN_TIMEOUT" ./obj/Vtb $args > "$log" 2>&1)
        pass=$(grep -c "^PIPE E2E PASS: $w-bit data path, L0 at rate $maxr" "$log")
        viol=$(grep -c "PIPE VIOLATION" "$log")
        bytes=$(grep -m1 "^pcie-pipe: bytes" "$log")
        # every byte position of the word carried transmitted and received symbols and K characters, on all lanes together
        ok=$(printf '%s\n' "$bytes" | python3 -I -c '
import re, sys
w = int(sys.argv[1]) // 8
t = sys.stdin.read()
m = {k: [int(x) for x in v.split(",")] for k, v in re.findall(r"(\w+)=\[([0-9, ]+)\]", t)}
good = len(m) >= 4 and all(m[k][p] > 100 for k in ("tx_sym", "rx_sym") for p in range(w)) and all(m[k][p] > 0 for k in ("tx_k", "rx_k") for p in range(w)) and all(m[k][p] == 0 for k in ("tx_sym", "rx_sym", "tx_k", "rx_k") for p in range(w, 4))
print("yes" if good else "no")
' "$w")
        if [ "$pass" = 1 ] && [ "$viol" = 0 ] && [ "$ok" = yes ]; then
          echo "PASS  x$lanes $w-bit gen$((maxr + 1)) $variant: $(grep -m1 '^PIPE E2E PASS' "$log" | sed 's/.*checker clean; //')"
        else
          echo "FAIL  x$lanes $w-bit gen$((maxr + 1)) $variant: pass=$pass violations=$viol bytes-ok=$ok  $(grep -m1 'PIPE E2E' "$log")"; fail=$((fail + 1))
        fi
      done
      # the per-lane fault matrix runs on the 8-bit builds: at 16 / 32 bits the width adapter re-times TxElecIdle to word boundaries and recomputes
      # TxDataValid, so the three pin-level idle faults (2, 7, 10) never reach the PHY pins as the MAC drove them (the other 27 do)
      if [ "$maxr" = 1 ] && [ "$w" = 8 ] && [ -z "${NO_FAULTS:-}" ]; then
        for fl in 1 $((lanes - 1)); do
          out=$(FAULT_LANE=$fl CPUS=$CPUS "$HERE/tools/pipe/run_faults.sh" "$dir" 2>&1)
          nfail=$(printf '%s\n' "$out" | grep -c '^FAIL')
          npass=$(printf '%s\n' "$out" | grep -c '^PASS')
          echo "      x$lanes $w-bit faults on lane $fl: $npass PASS, $nfail FAIL"
          if [ "$nfail" != 0 ]; then printf '%s\n' "$out" | grep '^FAIL'; fail=$((fail + nfail)); fi
        done
      fi
    done
  done
done
echo "multi-lane runs: $fail failure(s)"
exit $((fail > 0))
