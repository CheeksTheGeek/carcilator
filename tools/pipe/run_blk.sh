#!/bin/bash
# The block-mode SystemVerilog MAC (rtl/pipe_ref/pipe_blkmac.sv) under Carcilator against the Rust spec-mode partner: the positive runs (reset, detect,
# power-up, Polling / Configuration / L0 at 2.5 GT/s, speed change to 8.0 GT/s, Recovery.Equalization phases 1..3, Recovery.Idle, L0 in 128b/130b
# blocks, every checker silent; then on to 16.0 GT/s and 32.0 GT/s with an equalization at each rate) and one negative run per rule: the MAC commits
# one defect (+BLK_FAULT=n) and the run counts only if the rule's own id is reported (never a timeout); the matches of the id are printed.
# The MAC equalizes over the PIPE message bus (GetLocalPresetCoefficients / LocalFS / LF / TxDeemph / RxEqEval, PIPE 7.1.16, 9.8 .. 9.10): every run is against a
# PHY with dynamic preset coefficients (+PIPE_MBEQ=1), and a second positive run per build against a PHY whose FS / LF / presets are not the model's
# (+PIPE_MBEQ=alt, FS 20 / LF 6: the MAC's final C-1 + C0 + C+1 must sum to 20, which a MAC that used the tables of train.rs cannot do). The positive runs also
# require non-zero message bus counts on both sides (PASS line of the testbench, 'pcie-pipe: mbeq' line of the PHY).
# In L0 at 8.0 GT/s and above the MAC sends a Standard SKP OS every 372 blocks (Data Parity and LFSR of its scrambler; the lane checker's PHY-SKP-02..04);
# the positive runs hold L0 for +HOLD (default 9000 PCLK) and require at least two of them; faults 20 (wrong LFSR) and 21 (none sent) are the negative runs.
# Three builds: <root>/r2 (8.0 GT/s, PCLK 500 MHz), <root>/r3 (16.0 GT/s, 500 MHz), <root>/r4 (32.0 GT/s, 1000 MHz: Table 3-1 on the 32-bit path).
# Usage: tools/pipe/run_blk.sh <out root>     (no default: pick your own scratch directory)
# Env: CPUS (default 2-3), CARC, CARC_SRC, TMPDIR, PIPE_TARGET_ROOT as in build_blk.sh; RUN_TIMEOUT (per run, default 600 s); SKIP_BUILD=1 reuses
#      the builds; RATES (default "2 3 4") picks the builds.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
ROOT=${1:?usage: run_blk.sh <out root>}
CPUS=${CPUS:-2-3}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
RATES=${RATES:-2 3 4}
HOLD=${HOLD:-9000}    # PCLKs held in L0 after the last rate (>= 2 SKP OS intervals at every rate: 372 blocks x 4 words x N PCLK)
mkdir -p "$ROOT"
fail=0
# fault -> rule id, per build (a fault is a no-op below the rate it acts at, so each build lists the faults that act there)
faults_for() {
  case "$1" in
    2) echo "20:PHY-SKP-02 21:PHY-SKP-04 1:PHY-EQ-01 2:PHY-TS-03 3:PHY-TS-04 4:PHY-TS-05 5:PHY-EI-01 6:PIPE-BLK-02a 7:PIPE-BLK-01 12:PIPE-REG-09 13:PIPE-REG-12 14:PIPE-REG-08 15:PIPE-REG-04 16:PIPE-REG-05 17:PIPE-REG-07 19:PIPE-MB-02" ;;
    3) echo "20:PHY-SKP-02 21:PHY-SKP-04 8:PHY-SDS-02 10:PHY-OS-01 11:PHY-SKP-05 18:PIPE-REG-11" ;;
    4) echo "20:PHY-SKP-02 21:PHY-SKP-04 8:PHY-SDS-02 9:PHY-SDS-01 10:PHY-OS-01 11:PHY-SKP-05 18:PIPE-REG-11" ;;
  esac
}
for R in $RATES; do
  B="$ROOT/r$R"
  if [ -z "${SKIP_BUILD:-}" ]; then
    BLK_MAXR=$R CPUS=$CPUS "$HERE/tools/pipe/build_blk.sh" "$B" > "$ROOT/r$R.build.log" 2>&1 || { echo "FAIL  build r$R (see $ROOT/r$R.build.log)"; exit 1; }
  fi
  V="$B/obj/Vtb"
  log="$ROOT/r$R.positive.log"
  for mode in 1 alt; do
    log="$ROOT/r$R.positive.$mode.log"
    extra=""; [ "$mode" = alt ] && extra="+EXPECT_FS=20"
    taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$V" +PIPE_SPEC=1 +PIPE_MBEQ=$mode +HOLD=$HOLD $extra > "$log" 2>&1
    # both sides counted the flow: the PHY's GetLocalPresetCoefficients (11 per rate trained) and RxEqEval answers, non-zero
    cnt=$(sed -n 's/.*pcie-pipe: mbeq get=\([0-9]*\) eval=\([0-9]*\).*/\1 \2/p' "$log" | head -1)
    g=${cnt%% *}; e=${cnt##* }
    if grep -q "^BLK E2E PASS" "$log" && ! grep -q "PIPE VIOLATION" "$log" && [ "${g:-0}" = $(( (R - 1) * 11 )) ] && [ "${e:-0}" -ge 2 ]; then
      echo "PASS  positive r$R (+PIPE_MBEQ=$mode; PHY get=$g eval=$e): $(grep -m1 '^BLK E2E PASS' "$log")"
    else
      echo "FAIL  positive r$R (+PIPE_MBEQ=$mode; PHY get=${g:-?} eval=${e:-?}): $(grep -m1 'BLK E2E' "$log")"; fail=$((fail + 1))
    fi
  done
  for pair in $(faults_for "$R"); do
    n=${pair%%:*}; id=${pair#*:}
    log="$ROOT/r$R.fault$n.log"
    # the SKP faults need a hold in L0 of several SKP OS intervals (372 blocks); the others end soon after L0
    hold=0; [ "$n" = 20 ] || [ "$n" = 21 ] && hold=$HOLD
    taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$V" +PIPE_SPEC=1 +PIPE_MBEQ=1 +HOLD=$hold +BLK_FAULT="$n" > "$log" 2>&1
    m=$(grep -c "PIPE VIOLATION.* $id\b\|PIPE VIOLATION: $id" "$log")
    if [ "$m" -gt 0 ] && ! grep -q "E2E TIMEOUT" "$log"; then
      echo "PASS  r$R fault $n -> $id ($m matches): $(grep -m1 "$id" "$log" | cut -c1-120)"
    else
      echo "FAIL  r$R fault $n -> $id (0 matches or timeout): $(grep -m1 'PIPE VIOLATION\|E2E' "$log" | cut -c1-120)"; fail=$((fail + 1))
    fi
  done
done
[ "$fail" = 0 ] && echo "ALL PASS" || echo "$fail FAILURE(S)"
exit "$fail"
