#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run the ddr5mod Carcilator testbenches (RCD, data buffer, SPD5118 hub) and check the outcome lines.
# Usage: tools/ddr5mod/run_all.sh [rcd|db|spd5|sb|ckd|mr|rdimm|cudimm|<substring of a run name> ...]      (default: everything)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/d5mod/out), JOBS (parallel runs, default 6), RUN_TIMEOUT (per run, default 600 s),
#      MOD_TIMEOUT (per module run, default 3000 s), MEM_BYTES (address-space cap per run, default 8 GiB), CORES (space separated cores, default 2..13), SKIP_BUILD=1 (reuse the builds),
#      D5MTOOL (the d5mtool example binary), CARGO_TARGET_DIR (default /mnt/bulk/carc-target/d5mod),
#      D5M_TAG (prefix of the per-testbench Carcilator target dirs /mnt/bulk/carc-target/<tag>-<build>, default d5mod).
# Every run is one script (or one set of plusargs) against one build:
#   PASS            the run ended ("MOD E2E DONE"), no `MOD VIOLATION` line, every monitor made checks (checks > 0)
#   FAIL:<RULE-ID>  the `MOD VIOLATION` lines name exactly that one rule ID (the injected, expected defect); a watchdog / parse failure or
#                   an unrelated rule never counts
# The SPD5 runs must also show periph's I2C bus checker clean ("I2C VIOLATIONS: 0").
# Exit 1 unless at least one run executed and every run was classified OK.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/d5mod/out}
JOBS=${JOBS:-6}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
MEM_BYTES=${MEM_BYTES:-8589934592}
CORES=(${CORES:-2 3 4 5 6 7 8 9 10 11 12 13})
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/d5mod}
export PATH=/root/.cargo/bin:$PATH CARGO_PROFILE_RELEASE_DEBUG=0 TMPDIR=${TMPDIR:-/mnt/bulk/carc-scratch-models/d5mod}
D5MTOOL=${D5MTOOL:-$CARGO_TARGET_DIR/release/examples/d5mtool}
mkdir -p "$OUT_ROOT/logs" "$OUT_ROOT/scripts" "$TMPDIR"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"
WANT=("$@")

( cd "$HERE" && taskset -c 1-15,17-31 cargo build -j4 --release --example d5mtool -p ddr5mod >/dev/null 2>&1 ) || { echo "d5mtool build failed"; exit 1; }
if [ "${SKIP_BUILD:-0}" != 1 ]; then
  # one build per (kind, parameter set): RCD generation 0 at 416 ps and generation 5 at 217 ps, the data buffer, the SPD5 hub
  build() { "$HERE/tools/ddr5mod/build.sh" "$1" "$OUT_ROOT/$2" "${@:3}" > "$OUT_ROOT/logs/build_$2.log" 2>&1 || { echo "build $2 failed"; tail -20 "$OUT_ROOT/logs/build_$2.log"; exit 1; }; }
  TAG=${D5M_TAG:-d5mod}
  CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/$TAG-rcd0 build rcd rcd0 -G GEN=0 -G TCK_PS=416
  CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/$TAG-rcd5 build rcd rcd5 -G GEN=5 -G TCK_PS=217
  CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/$TAG-db build db db -G TCK_PS=416
  CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/$TAG-spd5 build spd5 spd5 -G MODTYPE=1
  CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/$TAG-sb build sb sb
  CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/$TAG-ckd build ckd ckd
  CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/$TAG-mr build mr mr
  CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/$TAG-rdimm build rdimm rdimm -G GEN=0
  CARCILATOR_TARGET_DIR=/mnt/bulk/carc-target/$TAG-cudimm build cudimm cudimm
fi

classify() { # log expect build
  local log=$1 exp=$2 b=$3 ids chk
  grep -q "^MOD E2E DONE" "$log" || { echo "run did not finish"; return; }
  ids=$(grep -o "^MOD VIOLATION \[[^]]*\] [A-Z0-9]*-[A-Z0-9]*" "$log" | awk '{print $NF}' | sort -u | tr '\n' ' ')
  if grep -q "^I2C VIOLATIONS" "$log" && ! grep -q "^I2C VIOLATIONS: 0" "$log"; then echo "bus checker not clean"; return; fi
  if [ "$b" = spd5 ] && ! grep -q "^I2C VIOLATIONS: 0" "$log"; then echo "the I2C bus checker did not report"; return; fi
  # every monitor of the run (instance names ending in `mon`) must have made checks
  if grep -q "^MOD SUMMARY \[[^]]*mon\]" "$log"; then
    chk=$(sed -n 's/^MOD SUMMARY \[[^]]*mon\].* checks=\([0-9]*\).*/\1/p' "$log" | sort -n | head -1)
    [ "${chk:-0}" -gt 0 ] || { echo "a monitor made no checks"; return; }
  fi
  if [ "$b" = rdimm ] || [ "$b" = cudimm ]; then
    local tag=${b^^}
    # the DRAM models must end clean in every module run, also in the fault runs (their defects sit on paths the DRAMs do not use): no other rule
    grep -q "^DDR5 VIOLATIONS: 0" "$log" || { echo "the DRAM models did not report DDR5 VIOLATIONS: 0"; return; }
    if [ "$exp" = PASS ]; then
      grep -q "^MOD $tag: PASS" "$log" || { echo "the module run did not pass its data checks"; return; }
    fi
  fi
  case "$exp" in
    PASS) if [ -z "$ids" ]; then echo OK; else echo "expected PASS, saw [${ids}]"; fi ;;
    FAIL:*) local id=${exp#FAIL:}; if [ "$ids" = "$id " ]; then echo OK; else echo "expected only $id, saw [${ids}]"; fi ;;
  esac
}

pids=(); n=0
launch() { # name build expect scriptgen... -- runargs...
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
    tmo=$RUN_TIMEOUT; case "$b" in rdimm|cudimm) tmo=${MOD_TIMEOUT:-3000} ;; esac
    taskset -c "$core" prlimit --as="$MEM_BYTES" -- timeout "$tmo" "$OUT_ROOT/$b/obj/Vtb" "$@" > "$log" 2>&1
    r=$(classify "$log" "$exp" "$b")
    echo "$name|$exp|$r" >> "$SUMMARY"
    rm -f "$OUT_ROOT/scripts/$name.scr" "$OUT_ROOT/scripts/$name.scr.clk"
  ) &
  pids+=($!)
  if [ ${#pids[@]} -ge "$JOBS" ]; then wait "${pids[0]}"; pids=("${pids[@]:1}"); fi
}

# a scenario run: gen kind args -> the script and the expectation / defect from the tool
scen() { # name build tool-args...  (tool prints EXPECT / FAULT)
  local name=$1 b=$2; shift 2
  local info exp fault
  info=$("$D5MTOOL" "$@" "$OUT_ROOT/scripts/$name.scr") || { echo "$name|?|scenario generation failed" >> "$SUMMARY"; return; }
  exp=$(echo "$info" | sed -n 's/^EXPECT //p')
  fault=$(echo "$info" | sed -n 's/^FAULT //p')
  [ "$exp" = PASS ] || exp="FAIL:$exp"
  case "$b" in
    rcd*) launch "$name" "$b" "$exp" +SCRIPT="$OUT_ROOT/scripts/$name.scr" +CLKSEG="$OUT_ROOT/scripts/$name.scr.clk" ${fault:++RCD_FAULT=$fault} ;;
    db) launch "$name" "$b" "$exp" +SCRIPT="$OUT_ROOT/scripts/$name.scr" +CLKSEG="$OUT_ROOT/scripts/$name.scr.clk" ${fault:++DB_FAULT=$fault} ;;
  esac
}

# ------------------------------------------------------------------ RCD: every rule, both kinds; generation 0 DDR, generation 5 DDR and SDR subsets
while read -r id kinds; do
  for k in ${kinds//,/ }; do
    scen "rcd0_${id}_$k" rcd0 rcd "$id" "$k" 0 416 ddr
    scen "rcd5_${id}_$k" rcd5 rcd "$id" "$k" 5 217 ddr
  done
done < <("$D5MTOOL" rules rcd)
for id in RCD-O2 RCD-O12 RCD-I1 RCD-I3; do
  while read -r rid kinds; do
    [ "$rid" = "$id" ] || continue
    for k in ${kinds//,/ }; do scen "rcd0_${id}_${k}_sdr" rcd0 rcd "$id" "$k" 0 416 sdr; done
  done < <("$D5MTOOL" rules rcd)
done

# ------------------------------------------------------------------ data buffer
while read -r id kinds; do
  for k in ${kinds//,/ }; do scen "db_${id}_$k" db db "$id" "$k" 416; done
done < <("$D5MTOOL" rules db)

# ------------------------------------------------------------------ SPD5 hub: the reference image of three module types, one run per negative image, protect probes
for mt in 1 2 5; do
  launch "spd5_pass_mod$mt" spd5 PASS +SPD5_MODTYPE=$mt
done
while read -r id kind; do
  if [ "$kind" = wp ]; then
    launch "spd5_${id}_nothing_protected" spd5 "FAIL:$id" +SPD5_WP=0
    launch "spd5_${id}_block8_open" spd5 "FAIL:$id" +SPD5_WP=0xFF
  else
    for mt in 1 2; do launch "spd5_${id}_mod$mt" spd5 "FAIL:$id" +SPD5_FAULT="$id" +SPD5_MODTYPE=$mt; done
  fi
done < <("$D5MTOOL" rules spd5)
# the hub device rules the I2C probe judges at pin level: one clean probe run and one run per device defect
launch "spd5_probe_clean" spd5 PASS +SPD5_PROBE=1 +SPD5_TEMP=-40
while read -r id fault; do
  launch "spd5_probe_${id}" spd5 "FAIL:$id" +SPD5_PROBE=1 +SPD5_TEMP=-40 +HUB_FAULT="$fault"
done < <("$D5MTOOL" rules hub)
# the 20-seed sweep of the SPD5 module runs: the shuffled page order and the module type change with the seed
for s in $(seq 1 "${SEEDS:-20}"); do
  launch "spd5_seed$s" spd5 PASS +SPD5_SEED=$s +SPD5_MODTYPE=$(( s % 2 == 0 ? 2 : (s % 3 == 0 ? 5 : 1) ))
done

# ------------------------------------------------------------------ sideband bus at pin level (I2C / I3C Basic SDR): the I3C-* rules and the hub CCC rules
while read -r key kinds; do
  for k in ${kinds//,/ }; do
    exp=$("$D5MTOOL" sb "$key" "$k" | sed -n 's/^EXPECT //p')
    [ "$exp" = PASS ] || exp="FAIL:$exp"
    launch "sb_${key}_$k" sb "$exp" +SB_SCEN="${key}:$k"
  done
done < <("$D5MTOOL" rules sb)

# ------------------------------------------------------------------ DDR5CKD01 clock driver: pin scripts, the model's host rules and the independent output monitor
while read -r key kinds; do
  for k in ${kinds//,/ }; do
    info=$("$D5MTOOL" ckd "$key" "$k" "$OUT_ROOT/scripts/ckd_${key}_$k.scr") || { echo "ckd_${key}_$k|?|scenario generation failed" >> "$SUMMARY"; continue; }
    exp=$(echo "$info" | sed -n 's/^EXPECT //p')
    fault=$(echo "$info" | sed -n 's/^FAULT //p')
    [ "$exp" = PASS ] || exp="FAIL:$exp"
    launch "ckd_${key}_$k" ckd "$exp" +SCRIPT="$OUT_ROOT/scripts/ckd_${key}_$k.scr" ${fault:++CKD_FAULT=$fault}
  done
done < <("$D5MTOOL" rules ckd)

# ------------------------------------------------------------------ MRDIMM configuration limits (DCK period, mode, SPD module type)
while read -r key kinds; do
  for k in ${kinds//,/ }; do
    info=$("$D5MTOOL" mr "$key" "$k")
    exp=$(echo "$info" | sed -n 's/^EXPECT //p')
    margs=$(echo "$info" | sed -n 's/^ARGS //p')
    [ "$exp" = PASS ] || exp="FAIL:$exp"
    # shellcheck disable=SC2086
    launch "mr_${key}_$k" mr "$exp" $margs
  done
done < <("$D5MTOOL" rules mr)

# ------------------------------------------------------------------ module integration: RDIMM (RCD + two sub-channels) and CUDIMM (CKD), fault runs in module context, 20-seed sweep
launch "rdimm_pass" rdimm PASS
launch "rdimm_spd_S7" rdimm "FAIL:SPD5-S7" +MOD_SPD_FAULT=SPD5-S7
launch "rdimm_rcd_no_invert" rdimm "FAIL:RCD-O4" +RCD_FAULT=no_invert
launch "cudimm_pass" cudimm PASS +SB_SCEN=MOD-CU:clean
launch "cudimm_spd_S7" cudimm "FAIL:SPD5-S7" +SB_SCEN=MOD-CU:clean +MOD_SPD_FAULT=SPD5-S7
for s in $(seq 1 "${SEEDS:-20}"); do
  launch "rdimm_seed$s" rdimm PASS +SEED=$s
done
for s in 1 2 3 4; do
  launch "cudimm_seed$s" cudimm PASS +SB_SCEN=MOD-CU:clean +SEED=$s
done
wait

total=$(wc -l < "$SUMMARY")
ok=$(grep -c '|OK$' "$SUMMARY")
echo "runs: $total  ok: $ok"
sort "$SUMMARY" > "$SUMMARY.sorted"
grep -v '|OK$' "$SUMMARY.sorted" || true
# every family must have run (unless the run was narrowed on the command line)
if [ ${#WANT[@]} -eq 0 ]; then
  for fam in rcd0_ rcd5_ db_ spd5_ sb_ ckd_ mr_ rdimm_ cudimm_; do
    nf=$(grep -c "^$fam" "$SUMMARY")
    echo "family $fam: $nf runs"
    [ "$nf" -gt 0 ] || { echo "family $fam did not run"; exit 1; }
  done
fi
[ "$total" -gt 0 ] && [ "$ok" = "$total" ]
