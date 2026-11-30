#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run the SPD end-to-end testbenches under Carcilator and check the outcome lines.
# Usage: tools/spd/run_all.sh [rust|rtl|ruleID ...]      (default: everything)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/spd/out), JOBS (parallel runs, default 6), RUN_TIMEOUT (per run, default 400 s),
#      CORES (space separated cores for the runs, default 2..13), SPDTOOL (the spdtool example binary), SKIP_BUILD=1 (reuse the builds).
# Two builds: `rust` (host = the Rust spd_host judging every rule, I2C Fast-mode Plus) and `rtl` (host = rtl/spd_ref_host/spd_ref_host.sv,
# Fast-mode 400 kHz, judging the rules listed in SV_RULES). Every run is selected by plusargs (module kind, injected fault, protect mask):
#   PASS            "SPD E2E PASS", no VIOLATION line, no "FAIL"
#   FAIL:<RULE-ID>  "SPD E2E FAIL:" and the SPD VIOLATION lines name exactly that one rule ID (the injected, expected defect); a watchdog
#                   timeout or an unrelated failure never counts
#   FAILSB          "SPD E2E FAIL [scoreboard]" (a bus-level mismatch between two reads, or the golden image) and no rule violation
# Every run must also show the periph I2C bus checker clean ("I2C VIOLATIONS: 0" and no "I2C VIOLATION" line).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/spd/out}
JOBS=${JOBS:-6}
RUN_TIMEOUT=${RUN_TIMEOUT:-400}
CORES=(${CORES:-2 3 4 5 6 7 8 9 10 11 12 13})
SPDTOOL=${SPDTOOL:-/mnt/bulk/carc-target/spd/release/examples/spdtool}
export PATH=/root/.cargo/bin:$PATH
mkdir -p "$OUT_ROOT/logs"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"
WANT=("$@")

# rules the RTL host implements (header of spd_ref_host.sv)
SV_RULES="SPD-S1 SPD-S2 SPD-S3 SPD-S4 SPD-S5 SPD-S6 SPD-S7 SPD-S8 SPD-S9 SPD-S10 SPD-K1 SPD-K2 SPD-D1 SPD-D2 SPD-D3 SPD-D4 SPD-D5 SPD-D6 SPD-D9 SPD-D10 SPD-D11 SPD-D12 SPD-T1 SPD-T2 SPD-T3 SPD-T4 SPD-T5 SPD-C1 SPD-C2 SPD-C6 SPD-C7 SPD-M1 SPD-M2"

if [ "${SKIP_BUILD:-0}" != 1 ]; then
  "$HERE/tools/spd/build.sh" rust "$OUT_ROOT/rust" -G HOST=0 -G MODE=2 -G HZ=1000000 -G PROBE=1 > "$OUT_ROOT/logs/build_rust.log" 2>&1 || { echo "build rust failed"; tail -20 "$OUT_ROOT/logs/build_rust.log"; exit 1; }
  "$HERE/tools/spd/build.sh" rtl "$OUT_ROOT/rtl" -G HOST=1 -G MODE=1 -G HZ=400000 -G PROBE=1 > "$OUT_ROOT/logs/build_rtl.log" 2>&1 || { echo "build rtl failed"; tail -20 "$OUT_ROOT/logs/build_rtl.log"; exit 1; }
fi
( cd "$HERE" && CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/spd} taskset -c 1-15,17-31 cargo build -j2 --release --example spdtool -p spd >/dev/null 2>&1 ) || { echo "spdtool build failed"; exit 1; }
for k in camm2 socamm2 solder; do
  "$SPDTOOL" ref $k "$OUT_ROOT/ref_$k.bin" && "$SPDTOOL" hex "$OUT_ROOT/ref_$k.bin" "$OUT_ROOT/ref_$k.hex"
done
kind_n() { case $1 in camm2) echo 0 ;; socamm2) echo 1 ;; solder) echo 2 ;; esac; }

# classify <log> <expect>: prints OK / the reason it is not
classify() {
  local log=$1 exp=$2 ids bus
  bus=$(grep -c "^I2C VIOLATION \[" "$log")
  if [ "$bus" != 0 ] || ! grep -q "^I2C VIOLATIONS: 0" "$log"; then echo "bus checker not clean"; return; fi
  ids=$(grep -o "^SPD VIOLATION \[[^]]*\] SPD-[A-Z0-9]*" "$log" | awk '{print $NF}' | sort -u | tr '\n' ' ')
  case "$exp" in
    PASS)
      if grep -q "^SPD E2E PASS" "$log" && [ -z "$ids" ] && ! grep -q "FAIL" "$log"; then echo OK; else echo "expected PASS"; fi ;;
    FAIL:*)
      local id=${exp#FAIL:}
      if grep -q "^SPD E2E FAIL:" "$log" && ! grep -q "watchdog" "$log" && [ "$ids" = "$id " ]; then echo OK; else echo "expected only $id, saw [${ids}]"; fi ;;
    FAILSB)
      if grep -q "^SPD E2E FAIL \[scoreboard\]" "$log" && [ -z "$ids" ]; then echo OK; else echo "expected a scoreboard failure, saw [${ids}]"; fi ;;
  esac
}

pids=(); n=0
launch() { # name build expect args...
  local name=$1 b=$2 exp=$3; shift 3
  if [ ${#WANT[@]} -gt 0 ]; then
    local hit=0 w
    for w in "${WANT[@]}"; do case "$name $b" in *"$w"*) hit=1 ;; esac; done
    [ $hit = 1 ] || return 0
  fi
  local core=${CORES[$((n % ${#CORES[@]}))]}
  n=$((n + 1))
  (
    log="$OUT_ROOT/logs/$name.log"
    taskset -c "$core" timeout "$RUN_TIMEOUT" "$OUT_ROOT/$b/obj/Vtb" "$@" > "$log" 2>&1
    r=$(classify "$log" "$exp")
    echo "$name|$exp|$r" >> "$SUMMARY"
  ) &
  pids+=($!)
  if [ ${#pids[@]} -ge "$JOBS" ]; then wait "${pids[0]}"; pids=("${pids[@]:1}"); fi
}

# ------------------------------------------------------------------ the Rust host: every rule of crates/spd
for k in camm2 socamm2 solder; do
  launch "rust_pass_$k" rust PASS +SPD_KIND=$(kind_n $k)
done
launch rust_pass_block9_protected rust PASS +SPD_KIND=0 +SPD_PROTECT=0x3FF
launch rust_P1_nothing_protected rust FAIL:SPD-P1 +SPD_KIND=0 +SPD_PROTECT=0
launch rust_P1_block8_open rust FAIL:SPD-P1 +SPD_KIND=1 +SPD_PROTECT=0xFF
launch rust_P2_block12_protected rust FAIL:SPD-P2 +SPD_KIND=2 +SPD_PROTECT=0x11FF
launch rust_P2_all_protected rust FAIL:SPD-P2 +SPD_KIND=0 +SPD_PROTECT=0xFFFF
launch rust_scoreboard_glitch rust FAILSB +SPD_KIND=0 +SPD_DEVFAULT=glitch:100
while read -r id kinds; do
  for k in ${kinds//,/ }; do
    launch "rust_${id}_$k" rust "FAIL:$id" +SPD_KIND=$(kind_n $k) +SPD_FAULT=$id
  done
done < <("$SPDTOOL" rules)

# ------------------------------------------------------------------ the RTL host: the rules of SV_RULES, against the same images
for k in camm2 socamm2 solder; do
  launch "rtl_pass_$k" rtl PASS +SPD_KIND=$(kind_n $k) +SPD_GOLDEN="$OUT_ROOT/ref_$k.hex"
done
launch rtl_pass_block9_protected rtl PASS +SPD_KIND=0 +SPD_PROTECT=0x3FF +SPD_GOLDEN="$OUT_ROOT/ref_camm2.hex"
launch rtl_P1_nothing_protected rtl FAIL:SPD-P1 +SPD_KIND=0 +SPD_PROTECT=0
launch rtl_P1_block8_open rtl FAIL:SPD-P1 +SPD_KIND=1 +SPD_PROTECT=0xFF
launch rtl_P2_block12_protected rtl FAIL:SPD-P2 +SPD_KIND=2 +SPD_PROTECT=0x11FF
launch rtl_P2_all_protected rtl FAIL:SPD-P2 +SPD_KIND=0 +SPD_PROTECT=0xFFFF
launch rtl_scoreboard_golden rtl FAILSB +SPD_KIND=0 +SPD_GOLDEN="$OUT_ROOT/ref_solder.hex"
while read -r id kinds; do
  case " $SV_RULES " in *" $id "*) ;; *) continue ;; esac
  for k in ${kinds//,/ }; do
    launch "rtl_${id}_$k" rtl "FAIL:$id" +SPD_KIND=$(kind_n $k) +SPD_FAULT=$id
  done
done < <("$SPDTOOL" rules)
wait

# ------------------------------------------------------------------ summary
total=$(wc -l < "$SUMMARY")
ok=$(grep -c '|OK$' "$SUMMARY")
echo "runs: $total  ok: $ok"
sort "$SUMMARY" > "$SUMMARY.sorted"
grep -v '|OK$' "$SUMMARY.sorted" || true
[ "$total" -gt 0 ] && [ "$ok" = "$total" ]
