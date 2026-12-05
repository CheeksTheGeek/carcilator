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
# Env: see common.sh; RUN_TIMEOUT (s, default 1500), NBDD_SEEDS (sweep: number of seeds, default 0 = none; the sweep is INFORMATIVE: the RTL fails it, docs/ref/oss-sdhci-nbdd.md;
#      NBDD_SEEDS_STRICT=1 makes a failing seed fail the script), NBDD_PAR (parallel seeds, default 10), NBDD_DEFS / NBDD_ARGS (extra carcilator args / plusargs).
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
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} ${NBDD_DEFS:-} -Mdir obj --top-module tb -Wno-fatal \
  -I"$PRIM/prim/rtl" -I"$PRIM/prim_generic/rtl" \
  "$OUT/shell_sd.sv" "$OUT/shell_nbdd.sv" \
  "$PRIM/prim_generic/rtl/prim_generic_flop.sv" "$PRIM/prim_generic/rtl/prim_generic_flop_2sync.sv" "$PRIM/prim_generic/rtl/prim_generic_ram_2p.sv" \
  "$PRIM/prim/rtl/prim_pulse_sync.sv" "$HERE/tools/oss/rtl/sdhci_nbdd_prims.sv" \
  "$RTL"/sd_card_detect.sv "$RTL"/sd_clock_div.sv "$RTL"/sd_cmd_ctrl.sv "$RTL"/sd_cmd_intf.sv "$RTL"/sd_dat_ctrl.sv "$RTL"/sd_dat_intf.sv "$RTL"/sd_host_intf.sv \
  "$HERE/tools/oss/rtl/tb_sdhci_nbdd.sv" \
  --rust-dep periph-carc="$HERE/crates/periph-carc" --rust-dep sdx-carc="$HERE/crates/sdx-carc" > build.log 2>&1 \
  || { tail -40 build.log; echo "OSS sdhci_nbdd: FAIL (build)"; exit 1; }
# the gate: the run must print `NBDD: PASS`, every checker rule id of the run must be a DOCUMENTED finding (NBDD_DOC, docs/ref/oss-sdhci-nbdd.md), nothing undocumented may appear.
# A negative control proves the gate can fail: the same RTL with the card identified at the transfer rate (+NBDD_FAST_ID: SD-T6 and SD-C6) must be rejected by the same check.
NBDD_DOC=${NBDD_DOC-}
ids_of() { grep -h "VIOLATION \[" "$1" | sed -E 's/.*VIOLATION \[[^]]*\] (SD-[A-Za-z0-9]+) .*/\1/' | sort -u | tr '\n' ' ' | sed 's/ $//'; }
undocumented() { local x r=""; for x in $1; do case " $NBDD_DOC " in *" $x "*) ;; *) r="$r $x" ;; esac; done; echo "$r" | sed 's/^ //'; }
runvtb() { # runvtb <log> <args...>
  local log=$1; shift
  # shellcheck disable=SC2086
  timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb +PERIPH_PER_RULE=2 "$@" ${NBDD_ARGS:-} > "$log" 2>&1
}
set +e
runvtb run.log
rc=$?
runvtb run_negative.log +NBDD_FAST_ID +NBDD_PROGRAM=pio1
rcn=$?
set -e
grep -E "^NBDD:" run.log | head -10
ids=$(ids_of run.log); bad=$(undocumented "$ids")
idsn=$(ids_of run_negative.log); badn=$(undocumented "$idsn")
echo "checker rules of the run: [$ids]  undocumented: [$bad]"
echo "negative control (+NBDD_FAST_ID): rules [$idsn]  undocumented: [$badn]"
seedok=1
seedfail=0
if [ "${NBDD_SEEDS:-0}" -gt 0 ]; then
  # the seed sweep: +SDX_SEED=1 .. n (register pacing, driver pacing): reported, not gated (the RTL fails it, see the document), unless NBDD_SEEDS_STRICT=1
  n=0
  for sd in $(seq 1 "$NBDD_SEEDS"); do
    ( set +e; runvtb "run_seed$sd.log" "+SDX_SEED=$sd"; echo $? > "run_seed$sd.rc" ) &
    n=$((n + 1))
    if [ $((n % ${NBDD_PAR:-10})) -eq 0 ]; then wait; fi
  done
  wait
  times=""
  for sd in $(seq 1 "$NBDD_SEEDS"); do
    t=$(grep -m1 -o "^NBDD: PASS \[[^]]*\] t=[0-9]*" "run_seed$sd.log" | sed 's/.*t=//')
    i=$(ids_of "run_seed$sd.log")
    if [ "$(cat "run_seed$sd.rc")" != 0 ] || [ -z "$t" ] || [ -n "$(undocumented "$i")" ]; then echo "seed $sd: FAIL (rc $(cat "run_seed$sd.rc"), t=[$t], rules [$i]): $(grep -m1 '^NBDD: FAIL' "run_seed$sd.log" | cut -c1-140)"; seedfail=$((seedfail + 1)); fi
    times="$times $t"
  done
  distinct=$(echo "$times" | tr ' ' '\n' | grep -v '^$' | sort -u | wc -l)
  echo "seed sweep: $NBDD_SEEDS seeds, $distinct distinct end times (ps):$(echo "$times" | tr ' ' '\n' | grep -v '^$' | sort -un | head -4 | tr '\n' ' ')..."
  echo "seed sweep: $((NBDD_SEEDS - seedfail)) of $NBDD_SEEDS seeds PASS with no rule id"
  if [ "${NBDD_SEEDS_STRICT:-0}" = 1 ] && [ "$seedfail" -gt 0 ]; then seedok=0; fi
fi
if [ $rc -eq 0 ] && grep -q "^NBDD: PASS" run.log && [ -z "$bad" ] && [ $rcn -eq 0 ] && grep -q "^NBDD: PASS" run_negative.log && [ -n "$badn" ] && [ $seedok -eq 1 ]; then
  echo "OSS sdhci_nbdd: PASS"
else
  echo "OSS sdhci_nbdd: FAIL (rc=$rc, negative control rc=$rcn, seeds ok=$seedok)"; exit 1
fi
