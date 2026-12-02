#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every hdmi end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/hdmi/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/hdmi/out), RUN_TIMEOUT (per run, default 900 s), CPUS (default 2), SKIP_BUILD=1, HDMI_TARGET_PREFIX (Carcilator target dir prefix).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            "<HDMI|CEC> E2E PASS", an empty "HDMI RULES" line, no VIOLATION line, no "scoreboard" line, every counter named in the run's counter field positive in the PASS
#                   line (name>=N: at least N) and the extra pattern (a grep -E) present in the log
#   FAIL:<IDS>      "E2E FAIL" and the "HDMI RULES [..] <ids>" line lists EXACTLY the rule ids given: the injected defect was caught by its own rule and by nothing else; a watchdog
#                   line is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/hdmi/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
CPUS=${CPUS:-2}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | testbench | build-time parameters ("quick" rasters are the 32 x 8 test raster, "vga" the 640 x 480 one)
CONFIGS=(
  "hd|link|"
  "seg|link|-G KIND=2 -G VIC=4"
  "pr|link|-G PR=1 -G FS=32000 -G NOM_N=4096 -G GCP=1 -G VIC=3"
  "dvi|link|-G KIND=1 -G MODE=2 -G FS=0"
  "vga|link|-G HACT=640 -G HFP=16 -G HSW=96 -G HBP=48 -G VACT=480 -G VFP=10 -G VSW=2 -G VBP=33 -G FRAMES=3 -G VIC=1 -G WATCH_US=2000000"
  "dc30|link|-G DEPTH=30 -G DC=1 -G FS=0 -G HFP=64 -G HSW=32 -G HBP=96"
  "dc36y|link|-G DEPTH=36 -G CSP=1 -G DC=1 -G FS=48000 -G HFP=64 -G HSW=32 -G HBP=96"
  "dc48|link|-G DEPTH=48 -G DC=1 -G GAMUT=1 -G FS=0 -G HFP=64 -G HSW=32 -G HBP=96"
  "y422|link|-G CSP=2 -G SPD=1 -G FS=0 -G HFP=64 -G HSW=32 -G HBP=96"
  "vsi3d|link|-G VSI=2 -G VSI_ARG=8 -G VSI_EXT=1 -G SPD=1 -G GAMUT=1 -G FS=0 -G HFP=64 -G HSW=32 -G HBP=96"
  "vsi4k|link|-G VSI=1 -G VSI_ARG=3 -G FS=0 -G HFP=64 -G HSW=32 -G HBP=96"
  "hpd|link|-G FRAMES=4000 -G FS=0 -G CHANGE_AT_US=60000 -G EXPECT_REREAD=1 -G REREAD_CHECK_US=240000 -G WATCH_US=900000"
  "ai|link|-G AI=1 -G MPEG=1 -G ACP=1 -G ISRC=1 -G HFP=64 -G HSW=32 -G HBP=96"
  "noai|link|-G AI=0 -G MPEG=1 -G ACP=1 -G ISRC=1 -G HFP=64 -G HSW=32 -G HBP=96"
  "h2d|link|-G KIND=0 -G CHANGE_KIND=1 -G FS=0 -G FRAMES=12 -G CHANGE_AT_US=60000 -G WATCH_US=900000"
  "d2h|link|-G KIND=1 -G MODE=2 -G CHANGE_KIND=0 -G FS=0 -G FRAMES=12 -G CHANGE_AT_US=60000 -G WATCH_US=900000"
  "cec1|cec|"
  "cec2|cec|-G NINIT=2 -G EXPECT_RX=10 -G EXPECT_FRAMES=16"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated) | extra grep -E pattern
NEED="frames>=12,islands,packets,audio_pk,audio_samples>=30,acr,infoframes>=12,hdmi_mode,pix_compared>=3072"
RUNS=(
  "hd|PASS||$NEED|E-EDID read done: blocks=2 hdmi=1 phys=1000 sums_ok=1 ack_fail=0 -> HDMI"
  "hd|FAIL:HDMI-B1|+FAULT=1"
  "hd|FAIL:HDMI-B2|+FAULT=2"
  "hd|FAIL:HDMI-K3|+FAULT=3"
  "hd|FAIL:HDMI-K5|+FAULT=4"
  "hd|FAIL:HDMI-A1|+FAULT=5"
  "hd|FAIL:HDMI-A2|+FAULT=6"
  "hd|FAIL:HDMI-A3|+FAULT=7"
  "hd|FAIL:HDMI-A5|+FAULT=8"
  "hd|FAIL:HDMI-K8|+FAULT=9"
  "hd|FAIL:HDMI-K1|+FAULT=10"
  "hd|FAIL:HDMI-K6|+FAULT=12"
  "hd|FAIL:HDMI-F1|+FAULT=13"
  "hd|FAIL:HDMI-F2|+FAULT=14"
  "hd|FAIL:HDMI-V1|+FAULT=15"
  "hd|FAIL:HDMI-C1|+FAULT=16"
  "hd|FAIL:HDMI-P1|+FAULT=17"
  "hd|FAIL:HDMI-P2|+FAULT=18"
  "hd|FAIL:HDMI-G3|+FAULT=19"
  "hd|FAIL:HDMI-G1|+FAULT=20 +HDMI_MODE=0"
  "hd|FAIL:HDMI-E2|+EDID_FAULT=1"
  "hd|FAIL:HDMI-E3|+EDID_FAULT=2"
  "hd|FAIL:HDMI-E4|+EDID_FAULT=3"
  "hd|FAIL:HDMI-E5|+EDID_FAULT=4 +HDMI_MODE=2"
  "hd|FAIL:HDMI-E7|+EDID_FAULT=5"
  "hd|FAIL:HDMI-E8|+EDID_FAULT=6"
  "hd|FAIL:HDMI-E10|+EDID_FAULT=7"
  "hd|FAIL:HDMI-H3|+DDC_FAULT=nack +HDMI_MODE=2"
  "hd|FAIL:HDMI-H1|+HPD_FAULT=5v"
  "seg|PASS||frames>=12,islands,packets,audio_pk,audio_samples>=30,acr,infoframes>=12,hdmi_mode,pix_compared>=3072|E-EDID read done: blocks=4 hdmi=1 phys=1000 sums_ok=1 ack_fail=0 -> HDMI"
  "pr|PASS||frames>=12,islands,packets,audio_pk,audio_samples>=20,acr,infoframes>=12,hdmi_mode,pix_compared>=3072,gcp|E-EDID read done: blocks=2 hdmi=1"
  "dvi|PASS||frames>=12,pix_compared>=3072|E-EDID read done: blocks=1 hdmi=0 .*-> +DVI"
  "dvi|FAIL:HDMI-M1,HDMI-M2|+FAULT=21"
  "vga|PASS||frames>=3,islands,packets,audio_samples>=30,acr,infoframes>=3,hdmi_mode,pix_compared>=900000|-> HDMI"
  "dc30|PASS||frames>=12,islands,packets,infoframes>=12,hdmi_mode,gcp>=12,pix_compared>=3072|depth=30"
  "dc30|FAIL:HDMI-D2|+FAULT=23"
  "dc30|FAIL:HDMI-D4|+FAULT=24"
  "dc36y|PASS||frames>=12,islands,packets,audio_pk,audio_samples>=20,acr,infoframes>=12,hdmi_mode,gcp>=12,pix_compared>=3072|depth=36"
  "dc48|PASS||frames>=12,islands,packets,infoframes>=12,hdmi_mode,gcp>=12,pix_compared>=3072|depth=48 "
  "dc48|FAIL:HDMI-K11|+FAULT=22"
  "y422|PASS||frames>=12,islands,packets,infoframes>=24,hdmi_mode,pix_compared>=3072,spd>=12|depth=24"
  "vsi3d|PASS||frames>=12,islands,packets,infoframes>=36,hdmi_mode,pix_compared>=3072,spd>=12,gamut>=12|depth=24"
  "vsi4k|PASS||frames>=12,islands,packets,infoframes>=24,hdmi_mode,pix_compared>=3072|depth=24"
  "hpd|PASS||frames>=4000,infoframes>=3900|E-EDID re-read verified: reads=2 phys=2000"
  "hpd|FAIL:HDMI-H2|+HPD_FAULT=pulse"
  "ai|PASS||frames>=12,islands,packets,audio_pk,audio_samples>=20,acr,infoframes>=24,hdmi_mode,pix_compared>=3072,mpeg>=12,acp>=12,isrc>=24|depth=24"
  "ai|FAIL:HDMI-K12|+FAULT=25"
  "ai|FAIL:HDMI-K13|+FAULT=26"
  "ai|FAIL:HDMI-K14|+FAULT=27"
  "ai|FAIL:HDMI-K15|+FAULT=28"
  "noai|PASS||frames>=12,islands,packets,infoframes>=24,hdmi_mode,pix_compared>=3072,mpeg>=12|depth=24"
  "noai|FAIL:HDMI-M4|+FAULT=29"
  "h2d|PASS||frames>=12,pix_compared>=3072,switches>=1|E-EDID changed kind: hdmi=0"
  "h2d|FAIL:HDMI-M1,HDMI-M2|+FAULT=30"
  "d2h|PASS||frames>=12,islands,packets,infoframes>=12,hdmi_mode,pix_compared>=3072,switches>=1|E-EDID changed kind: hdmi=1"
  "cec1|PASS||frames>=9,rx>=5,replies>=4|CEC TB: frames sent A=5 B=0, arbitration lost A=0 B=0"
  "cec1|FAIL:CEC-T1|+CECSRC_FAULT=1"
  "cec1|FAIL:CEC-T2|+CECSRC_FAULT=2"
  "cec1|FAIL:CEC-T3|+CECSRC_FAULT=3"
  "cec1|FAIL:CEC-T4|+CECSRC_FAULT=4"
  "cec1|FAIL:CEC-T5|+CECSRC_FAULT=5"
  "cec1|FAIL:CEC-T6|+CEC_FAULT=acklow"
  "cec1|FAIL:CEC-S1|+CECSRC_FAULT=8"
  "cec1|FAIL:CEC-F1|+CECSRC_FAULT=9"
  "cec1|FAIL:CEC-F2|+CECSRC_FAULT=10"
  "cec1|FAIL:CEC-F3|+CECSRC_FAULT=11"
  "cec1|FAIL:CEC-F5|+CECSRC_FAULT=12"
  "cec1|FAIL:CEC-F6|+CECSRC_FAULT=13"
  "cec1|FAIL:CEC-F4|+CECSRC_FAULT=14"
  "cec1|FAIL:CEC-T3|+CEC_GLITCH=1"
  "cec1|FAIL:CEC-T3,CEC-T7|+CEC_GLITCH=1 +CECSRC_FAULT=15"
  "cec2|PASS||frames>=16,rx>=10,replies>=8|arbitration lost A=0 B=[1-9]"
)

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  IFS='|' read -r name kind args <<< "$c"
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($kind $args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/hdmi/build.sh" "$kind" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need extra <<< "$r"
    [ "$rc" = "$name" ] || continue
    log="$OUT_ROOT/$name.$(echo "$pargs" | tr -c 'A-Za-z0-9=\n' '_').log"
    # shellcheck disable=SC2086
    taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs +HDMI_QUIET > "$log" 2>&1
    rules=$(grep -m1 '^HDMI RULES' "$log" | sed 's/^HDMI RULES \[[^]]*\] *//')
    pass=$(grep -c -E '^(HDMI|CEC) E2E PASS' "$log"); fail=$(grep -c -E '^(HDMI|CEC) E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
    case "$expect" in
      PASS)
        if [ "$pass" = 1 ] && [ "$fail" = 0 ] && [ -z "$rules" ] && ! grep -q -E 'VIOLATION|scoreboard' "$log"; then
          res="match"
          for k in $(echo "$need" | tr ',' ' '); do
            min=1
            case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
            v=$(grep -m1 -E '^(HDMI|CEC) E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
            if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
          done
          if [ "$res" = match ] && [ -n "${extra:-}" ] && ! grep -q -E -e "$extra" "$log"; then res="MISMATCH (pattern '$extra' not in the log)"; fi
        else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
      FAIL:*)
        ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' '\n' | LC_ALL=C sort | tr '\n' ' ' | sed 's/ $//')
        if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
    esac
    line="$name $pargs -> expect $expect: $res"
    echo "$line" | tee -a "$SUMMARY"
    case "$res" in match) n_ok=$((n_ok+1)) ;; *) n_bad=$((n_bad+1)) ;; esac
    grep -m2 -E '^(HDMI|CEC) E2E (PASS|FAIL)' "$log" | sed 's/^/    /' | tee -a "$SUMMARY"
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_ok" -gt 0 ] || { echo "no run executed (unknown config name or empty selection): failing" | tee -a "$SUMMARY" >&2; exit 1; }
[ "$n_bad" = 0 ]
