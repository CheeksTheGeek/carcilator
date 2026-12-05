#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# nbdd0121/sdhci (sd_host_intf: SD Host Controller with the SDHCI register set, PIO only, Apache-2.0) as the SD host of our SD card model
# (crates/periph-carc SdCard + SdMonitor): clone at the pinned commit, build under Carcilator with tools/oss/rtl/tb_sdhci_nbdd.sv. The design is
# UNMODIFIED: rtl/*.sv, the vendored lowRISC prim_pulse_sync / prim_assert and the prim_generic_* implementations are compiled as they are; the three
# primgen-generated wrappers (prim_flop, prim_flop_2sync, prim_ram_2p) come from tools/oss/rtl/sdhci_nbdd_prims.sv (the clone's primgen.py is NOT run).
# The registers are driven by sdx-carc's NbddBridge running sdx::sdhci::Driver::run_pio (the same program the behavioural model runs): init, 4-bit bus,
# PIO writes (CMD24, CMD25 + Auto CMD12, CMD23 + CMD25) and PIO read-backs. Results: docs/ref/oss-sdhci-nbdd.md.
# Build files of the clone that were read (nothing executed): sdhci.core (FuseSoC lint target, file list), verilator/lint_waiver.vlt, util/check_tool_requirements.py,
# tool_requirements.py, python-requirements.txt, vendor/lowrisc_ip/prim*/*.core, vendor/lowrisc_ip/prim/util/primgen.py (read, not run).
# Usage: tools/oss/sdhci_nbdd.sh [out dir]      Prints `OSS sdhci_nbdd: PASS|FAIL`.
# The gate (see docs/ref/oss-sdhci-nbdd.md, findings F1 .. F3):
#   * the unseeded run prints `NBDD: PASS`, no checker rule id, no finding line;
#   * the negative control (identification at the transfer rate) is rejected with SD-T6 / SD-C6;
#   * the seed sweep (NBDD_SEEDS, default 20; +SDX_SEED=1 .. n: register pacing, driver pacing) classifies EVERY seed: `clean` (NBDD: PASS, no rule id, no finding
#     line), `F1` (a seed that fails: it prints at least one `NBDD FINDING F1` line, its checker rule ids are within the documented set F1_RULES, and it reports
#     no other finding) or `UNEXPLAINED` (anything else: a failure without the finding, a pass with the finding, an undocumented rule id, a missing end time).
#     The gate FAILS on one UNEXPLAINED seed and when no seed at all showed the finding (a monitor that cannot fire proves nothing); the sweep is thereby a real
#     gate that passes exactly when the only thing that goes wrong is the documented hazard.
#   * NBDD_FIXPROOF=1 (default 1 when the sweep runs): the same sweep on a copy of the RTL with the documented hazard removed (tools/oss/nbdd_fix.py, a two
#     item reorder of the `unique case` in a COPY under the out dir; the clone stays unmodified): every seed must be clean and print no finding line, and the
#     seeds that failed on the original RTL must be exactly the seeds that showed the finding there (causal proof).
# Env: see common.sh; RUN_TIMEOUT (s, default 1500), NBDD_SEEDS (default 20; 0 = no sweep), NBDD_PAR (parallel seeds, default 10), NBDD_DEFS / NBDD_ARGS (extra
#      carcilator args / plusargs), NBDD_BUILD_ONLY (build the original RTL and stop), NBDD_FIXPROOF (0 skips the patched-RTL proof).
set -eu
. "$(dirname "$0")/common.sh"
PIN=e0587c599594906828b6f862259627343fcbe760
OUT=${1:-$OSS/out/sdhci_nbdd}
D=$OSS/sdhci_nbdd
# the clone exists outside the repository (git fetch of the pin when missing); verify the pin
if [ ! -d "$D/.git" ]; then oss_clone sdhci_nbdd https://github.com/nbdd0121/sdhci "$PIN"; fi
[ "$(git -C "$D" rev-parse HEAD)" = "$PIN" ] || { echo "clone of sdhci_nbdd is not at $PIN"; exit 1; }
[ -z "$(git -C "$D" status --porcelain)" ] || { echo "the sdhci_nbdd clone is modified"; exit 1; }
PRIM=$D/vendor/lowrisc_ip
RTL=$D/rtl
oss_shell_crates periph-carc sdx-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/periph/gen_shell.py" --proto sd --out "$OUT/shell_sd.sv"
python3 -I "$HERE/tools/sdx/gen_shell.py" --proto nbdd --out "$OUT/shell_nbdd.sv"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-sdhci-nbdd}

# build <dir> <rtl dir with sd_host_intf.sv> [target dir suffix]: the bench into <dir>/obj (one Carcilator target dir per design: a dir shared by different
# designs hands back another design's binary)
build() {
  local dir=$1 rtl=$2
  mkdir -p "$dir"
  ( cd "$dir"
    export CARCILATOR_TARGET_DIR="$CARCILATOR_TARGET_DIR${3:-}"
    # shellcheck disable=SC2086
    taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} ${NBDD_DEFS:-} -Mdir obj --top-module tb -Wno-fatal \
      -I"$PRIM/prim/rtl" -I"$PRIM/prim_generic/rtl" \
      "$OUT/shell_sd.sv" "$OUT/shell_nbdd.sv" \
      "$PRIM/prim_generic/rtl/prim_generic_flop.sv" "$PRIM/prim_generic/rtl/prim_generic_flop_2sync.sv" "$PRIM/prim_generic/rtl/prim_generic_ram_2p.sv" \
      "$PRIM/prim/rtl/prim_pulse_sync.sv" "$HERE/tools/oss/rtl/sdhci_nbdd_prims.sv" \
      "$rtl"/sd_card_detect.sv "$rtl"/sd_clock_div.sv "$rtl"/sd_cmd_ctrl.sv "$rtl"/sd_cmd_intf.sv "$rtl"/sd_dat_ctrl.sv "$rtl"/sd_dat_intf.sv "$rtl"/sd_host_intf.sv \
      "$HERE/tools/oss/rtl/tb_sdhci_nbdd.sv" \
      --rust-dep periph-carc="$HERE/crates/periph-carc" --rust-dep sdx-carc="$HERE/crates/sdx-carc" > build.log 2>&1 ) \
    || { tail -40 "$dir/build.log"; echo "OSS sdhci_nbdd: FAIL (build of $dir)"; exit 1; }
}
build "$OUT" "$RTL"
[ -z "${NBDD_BUILD_ONLY:-}" ] || { echo "OSS sdhci_nbdd: built (NBDD_BUILD_ONLY)"; exit 0; }

# ---------------------------------------------------------------------------------------------------------------------------- the gate
# The documented findings (docs/ref/oss-sdhci-nbdd.md): F1 may be accompanied by the checker rule SD-D3 (the data CRC16 of the block that read stale / unwritten
# buffer words) and by a read-back mismatch of the driver; nothing else is documented. NBDD_DOC lists the rule ids a CLEAN run may report (none).
NBDD_DOC=${NBDD_DOC-}
F1_RULES="SD-D3"
ids_of() { grep -h "VIOLATION \[" "$1" | sed -E 's/.*VIOLATION \[[^]]*\] (SD-[A-Za-z0-9]+) .*/\1/' | sort -u | tr '\n' ' ' | sed 's/ $//'; }
outside() { # outside <ids> <allowed ids>: the ids not in the allowed set
  local x r=""; for x in $1; do case " $2 " in *" $x "*) ;; *) r="$r $x" ;; esac; done; echo "$r" | sed 's/^ //'; }
findings_of() { grep -o "^NBDD FINDING F[0-9]*" "$1" | awk '{print $3}' | sort -u | tr '\n' ' ' | sed 's/ $//'; }
runvtb() { # runvtb <dir> <log> <args...>
  local dir=$1 log=$2; shift 2
  # shellcheck disable=SC2086
  ( cd "$dir" && timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb +PERIPH_PER_RULE=2 "$@" ${NBDD_ARGS:-} > "$log" 2>&1 )
}
cd "$OUT"
set +e
runvtb "$OUT" run.log
rc=$?
runvtb "$OUT" run_negative.log +NBDD_FAST_ID +NBDD_PROGRAM=pio1
rcn=$?
set -e
grep -E "^NBDD:" run.log | head -10
ids=$(ids_of run.log); bad=$(outside "$ids" "$NBDD_DOC"); fnd=$(findings_of run.log)
idsn=$(ids_of run_negative.log); badn=$(outside "$idsn" "$NBDD_DOC")
echo "checker rules of the unseeded run: [$ids]  undocumented: [$bad]  findings: [$fnd]"
echo "negative control (+NBDD_FAST_ID): rules [$idsn]  undocumented: [$badn]"

# sweep <dir> <tag>: run seeds 1..n on <dir>/obj/Vtb, classify; prints one line per non-clean seed and sets SW_CLEAN / SW_F1 / SW_UNEXPL / SW_FAILSEEDS / SW_F1SEEDS
sweep() {
  local dir=$1 tag=$2 n=0 sd t i f
  for sd in $(seq 1 "$NBDD_SEEDS"); do
    ( set +e; runvtb "$dir" "$OUT/${tag}_seed$sd.log" "+SDX_SEED=$sd"; echo $? > "$OUT/${tag}_seed$sd.rc" ) &
    n=$((n + 1))
    if [ $((n % ${NBDD_PAR:-10})) -eq 0 ]; then wait; fi
  done
  wait
  SW_CLEAN=0; SW_F1=0; SW_UNEXPL=0; SW_FAILSEEDS=""; SW_F1SEEDS=""; SW_TIMES=""
  for sd in $(seq 1 "$NBDD_SEEDS"); do
    local log="$OUT/${tag}_seed$sd.log" rcs
    rcs=$(cat "$OUT/${tag}_seed$sd.rc")
    t=$(grep -m1 -o "^NBDD: PASS \[[^]]*\] t=[0-9]*" "$log" | sed 's/.*t=//')
    i=$(ids_of "$log"); f=$(findings_of "$log")
    [ -z "$t" ] || SW_TIMES="$SW_TIMES $t"
    [ -z "$f" ] || SW_F1SEEDS="$SW_F1SEEDS $sd"
    if [ "$rcs" = 0 ] && [ -n "$t" ] && [ -z "$i" ] && [ -z "$f" ]; then
      SW_CLEAN=$((SW_CLEAN + 1))
    elif [ "$rcs" = 0 ] && [ -z "$t" ] && grep -q "^NBDD: FAIL" "$log" && [ "$f" = "F1" ] && [ -z "$(outside "$i" "$F1_RULES")" ]; then
      SW_F1=$((SW_F1 + 1)); SW_FAILSEEDS="$SW_FAILSEEDS $sd"
    else
      SW_UNEXPL=$((SW_UNEXPL + 1))
      echo "$tag seed $sd: UNEXPLAINED (rc $rcs, end time [$t], rules [$i], findings [$f]): $(grep -m1 '^NBDD: FAIL' "$log" | cut -c1-140)"
    fi
  done
}

sweepok=1
NBDD_SEEDS=${NBDD_SEEDS-20}
if [ "$NBDD_SEEDS" -gt 0 ]; then
  sweep "$OUT" sw
  distinct=$(echo "$SW_TIMES" | tr ' ' '\n' | grep -v '^$' | sort -u | wc -l)
  echo "seed sweep (original RTL): $NBDD_SEEDS seeds: $SW_CLEAN clean, $SW_F1 fail with exactly the documented finding F1 (seeds:$SW_FAILSEEDS), $SW_UNEXPL unexplained; $distinct distinct end times among the passing seeds"
  orig_fail="$SW_FAILSEEDS"; orig_f1="$SW_F1SEEDS"
  [ "$SW_UNEXPL" -eq 0 ] && [ "$SW_F1" -gt 0 ] || sweepok=0
  [ "$orig_fail" = "$orig_f1" ] || { echo "the seeds that fail [$orig_fail] are not the seeds that show F1 [$orig_f1]"; sweepok=0; }
  if [ "${NBDD_FIXPROOF:-1}" = 1 ]; then
    # the causal proof: the same RTL with the two items of the `unique case` reordered (a copy under the out dir)
    rm -rf "$OUT/fixed_rtl"; mkdir -p "$OUT/fixed_rtl"
    cp "$RTL"/*.sv "$OUT/fixed_rtl/"
    python3 -I "$HERE/tools/oss/nbdd_fix.py" "$OUT/fixed_rtl/sd_host_intf.sv"
    build "$OUT/fixed" "$OUT/fixed_rtl" -fixed
    set +e; runvtb "$OUT/fixed" "$OUT/fixed/run.log"; rcf=$?; set -e
    sweep "$OUT/fixed" fx
    echo "seed sweep (RTL with F1 removed): unseeded rc=$rcf $(grep -m1 '^NBDD: PASS' "$OUT/fixed/run.log" | cut -c1-60); $NBDD_SEEDS seeds: $SW_CLEAN clean, $SW_F1 fail with F1, $SW_UNEXPL unexplained"
    [ "$rcf" = 0 ] && grep -q "^NBDD: PASS" "$OUT/fixed/run.log" && [ "$SW_CLEAN" -eq "$NBDD_SEEDS" ] || sweepok=0
  fi
fi
if [ $rc -eq 0 ] && grep -q "^NBDD: PASS" run.log && [ -z "$bad" ] && [ -z "$fnd" ] && [ $rcn -eq 0 ] && grep -q "^NBDD: PASS" run_negative.log && [ -n "$badn" ] && [ $sweepok -eq 1 ]; then
  echo "OSS sdhci_nbdd: PASS"
else
  echo "OSS sdhci_nbdd: FAIL (rc=$rc, negative control rc=$rcn, sweep ok=$sweepok)"; exit 1
fi
