#!/bin/bash
# The block-mode SystemVerilog MAC (rtl/pipe_ref/pipe_blkmac.sv) under Carcilator against the Rust spec-mode partner: the positive runs (reset, detect,
# power-up, Polling / Configuration / L0 at 2.5 GT/s, speed change to 8.0 GT/s, Recovery.Equalization phases 1..3, Recovery.Idle, L0 in 128b/130b
# blocks, every checker silent; then on to 16.0 GT/s and 32.0 GT/s with an equalization at each rate) and one negative run per rule: the MAC commits
# one defect (+BLK_FAULT=n) and the run counts only if the rule's own id is reported (never a timeout); the matches of the id are printed.
# The MAC equalizes over the PIPE message bus (GetLocalPresetCoefficients / LocalFS / LF / TxDeemph / RxEqEval, PIPE 7.1.16, 9.8 .. 9.10): every run is against a
# PHY with dynamic preset coefficients (+PIPE_MBEQ=1), and a second positive run per build against a PHY whose FS / LF / presets are not the model's
# (+PIPE_MBEQ=alt, FS 20 / LF 6: the MAC's final C-1 + C0 + C+1 must sum to 20, which a MAC that used the tables of train.rs cannot do). The positive runs also
# require non-zero message bus counts on both sides (PASS line of the testbench, 'pcie-pipe: mbeq' line of the PHY).
# In L0 at 2.5 / 5.0 GT/s (8b/10b) the MAC sends a SKP OS (COM, three SKP) every 1316 Symbol Times (4.2.8.4: scheduled every 1180 to 1538): the lane checker's
# PHY-SKP-06..08 (Checker8::with_l0_skp); the positive runs hold L0 at 2.5 GT/s for +L0UNITS and at the last rate for +HOLD and require the counts (testbench);
# faults 27 (none), 28 (one per 100 Symbol Times), 29 (a data symbol in place of the third SKP) are the negative runs.
# In L0 at 8.0 GT/s and above the MAC sends a Standard SKP OS every 372 blocks (Data Parity and LFSR of its scrambler; the lane checker's PHY-SKP-02..04);
# the positive runs hold L0 for +HOLD (default 9000 PCLK) and require at least two of them; faults 20 (wrong LFSR) and 21 (none sent) are the negative runs.
# Four builds: <root>/r1 (5.0 GT/s, 8b/10b, PCLK 500 MHz, no equalization: the hop 2.5 -> 5.0 GT/s of the Downstream Port), <root>/r2 (8.0 GT/s, PCLK 500 MHz), <root>/r3 (16.0 GT/s, 500 MHz), <root>/r4 (32.0 GT/s, 1000 MHz: Table 3-1 on the 32-bit path).
# Usage: tools/pipe/run_blk.sh <out root>     (no default: pick your own scratch directory)
# Env: CPUS (default 2-3), CARC, CARC_SRC, TMPDIR, PIPE_TARGET_ROOT as in build_blk.sh; RUN_TIMEOUT (per run, default 600 s); SKIP_BUILD=1 reuses
#      the builds; RATES (default "2 3 4") picks the builds.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
ROOT=${1:?usage: run_blk.sh <out root>}
CPUS=${CPUS:-2-3}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
RATES=${RATES:-1 2 3 4}
L0U=${L0U:-800}       # 16-symbol units held in L0 at 2.5 GT/s (12800 symbols: nine SKP OS intervals of 1316)
HOLD=${HOLD:-9000}    # PCLKs held in L0 after the last rate (>= 2 SKP OS intervals at every rate: 372 blocks x 4 words x N PCLK)
mkdir -p "$ROOT"
fail=0
# fault -> rule id, per build (a fault is a no-op below the rate it acts at, so each build lists the faults that act there)
faults_for() {
  case "$1" in
    1) echo "23:PIPE-RATE-03 24:PIPE-RATE-01 25:PIPE-DV-01 26:PHY-RT-04 27:PHY-SKP-07 28:PHY-SKP-08 29:PHY-SKP-06" ;;
    2) echo "22:PIPE-REG-16 26:PHY-RT-04 27:PHY-SKP-07 28:PHY-SKP-08 29:PHY-SKP-06 20:PHY-SKP-02 21:PHY-SKP-04 1:PHY-EQ-01 2:PHY-TS-03 3:PHY-TS-04 4:PHY-TS-05 5:PHY-EI-01 6:PIPE-BLK-02a 7:PIPE-BLK-01 12:PIPE-REG-09 13:PIPE-REG-12 14:PIPE-REG-08 15:PIPE-REG-04 16:PIPE-REG-05 17:PIPE-REG-07 19:PIPE-MB-02" ;;
    3) echo "22:PIPE-REG-16 20:PHY-SKP-02 21:PHY-SKP-04 8:PHY-SDS-02 10:PHY-OS-01 11:PHY-SKP-05 18:PIPE-REG-11" ;;
    4) echo "22:PIPE-REG-16 20:PHY-SKP-02 21:PHY-SKP-04 8:PHY-SDS-02 9:PHY-SDS-01 10:PHY-OS-01 11:PHY-SKP-05 18:PIPE-REG-11" ;;
  esac
}
for R in $RATES; do
  B="$ROOT/r$R"
  if [ -z "${SKIP_BUILD:-}" ]; then
    BLK_MAXR=$R CPUS=$CPUS "$HERE/tools/pipe/build_blk.sh" "$B" > "$ROOT/r$R.build.log" 2>&1 || { echo "FAIL  build r$R (see $ROOT/r$R.build.log)"; exit 1; }
  fi
  V="$B/obj/Vtb"
  log="$ROOT/r$R.positive.log"
  modes="1 alt"; [ "$R" = 1 ] && modes=1     # no presets at 5.0 GT/s: nothing for the alternate PHY (FS 20) to change
  for mode in $modes; do
    log="$ROOT/r$R.positive.$mode.log"
    extra=""; [ "$mode" = alt ] && extra="+EXPECT_FS=20"
    # L0 at 2.5 GT/s is held for $L0U units of 16 symbols (several SKP OS intervals of 1316 symbols: 4.2.8.4) and L0 at the last rate for $HOLD PCLK
    taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$V" +PIPE_SPEC=1 +PIPE_MBEQ=$mode +HOLD=$HOLD +L0UNITS=$L0U $extra > "$log" 2>&1
    # both sides counted the flow: the PHY's GetLocalPresetCoefficients (11 per rate trained) and RxEqEval answers, non-zero
    cnt=$(sed -n 's/.*pcie-pipe: mbeq get=\([0-9]*\) eval=\([0-9]*\).*/\1 \2/p' "$log" | head -1)
    g=${cnt%% *}; e=${cnt##* }
    emin=3; imin=1; [ "$R" = 1 ] && { emin=0; imin=0; }
    # the InvalidRequest path (7.1.7, Figure 9-14): the MAC set InvalidRequest and asked for a second evaluation, as the PHY's register view saw it
    iv=$(sed -n 's/.* invalid=\([0-9]*\) second_eval=\([0-9]*\).*/\1 \2/p' "$log" | head -1)
    inv=${iv%% *}; sec=${iv##* }
    # the partner must have ended at the same rate as the MAC (its own final state line)
    pr=$(sed -n 's/.*pcie-pipe: partner final: .* rate \([0-9]*\) speed_changes.*/\1/p' "$log" | head -1)
    if grep -q "^BLK E2E PASS" "$log" && ! grep -q "PIPE VIOLATION" "$log" && [ "${g:-0}" = $(( (R - 1) * 11 )) ] && [ "${e:-0}" -ge "$emin" ] && [ "${pr:-x}" = "$R" ] && { [ "$R" = 1 ] || { [ "${inv:-0}" -ge "$imin" ] && [ "${sec:-0}" -ge "$imin" ]; }; }; then
      echo "PASS  positive r$R (+PIPE_MBEQ=$mode; PHY get=$g eval=$e invalid=${inv:-0} second_eval=${sec:-0}): $(grep -m1 '^BLK E2E PASS' "$log")"
    else
      echo "FAIL  positive r$R (+PIPE_MBEQ=$mode; PHY get=${g:-?} eval=${e:-?}): $(grep -m1 'BLK E2E' "$log")"; fail=$((fail + 1))
    fi
  done
  for pair in $(faults_for "$R"); do
    n=${pair%%:*}; id=${pair#*:}
    log="$ROOT/r$R.fault$n.log"
    # the SKP faults need a hold in L0 of several SKP OS intervals (372 blocks); the others end soon after L0
    hold=0; l0u=40
    case "$n" in 20|21) hold=$HOLD ;; 27|28|29) hold=$HOLD; l0u=$L0U ;; esac
    taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$V" +PIPE_SPEC=1 +PIPE_MBEQ=1 +HOLD=$hold +L0UNITS=$l0u +BLK_FAULT="$n" > "$log" 2>&1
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
