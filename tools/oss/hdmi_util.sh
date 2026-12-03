#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# hdl-util/hdmi (src/*.sv, MIT / Apache-2.0: an HDMI 1.4a transmitter with video, audio and InfoFrames) as the source of our HDMI link sink
# (crates/hdmi-carc HdmiLinkSink: character decoder, bit-exact pixel and audio comparison, the HDMI link rule checker): clone at the pinned
# commit, build under Carcilator with tools/oss/rtl/tb_hdmi_util.sv, run 640x480 (VIC 1) with audio in HDMI mode (four-state and two-state:
# the design leaves HB1 / HB2 of its Audio Clock Regeneration header at 8'dX) and with DVI_OUTPUT (DVI mode).
# The design is unmodified; only src/*.sv are compiled (sim/, test/, top/ are not run). The run passes when the sink's own verdict is PASS or
# every complaint of the sink is one of the documented findings of docs/ref/oss-hdmi-util.md (checked per run below) AND the pixel and audio
# comparisons have no mismatch where they are expected to hold.
# Usage: tools/oss/hdmi_util.sh [out dir]      Prints `OSS hdmi-util: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 1500), HDMI_UTIL_DEFS (extra carcilator args), CFGS (default "hdmi hdmi2s dvi"), PER_RULE (default 3).
set -eu
. "$(dirname "$0")/common.sh"
PIN=517e21413d90affef34584c535e366be85a6b4cb
OUT=${1:-$OSS/out/hdmi_util}
oss_clone hdmi https://github.com/hdl-util/hdmi "$PIN"
SRC=$OSS/hdmi/src
oss_shell_crates hdmi-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/hdmi/gen_shell.py" --out "$OUT/shell.sv"
cd "$OUT"
fail=0
# cfg: the Carcilator build (four-state, two-state, DVI)
for cfg in ${CFGS:-hdmi hdmi2s dvi}; do
  case $cfg in
    hdmi)   G="" ;;
    hdmi2s) G="--two-state" ;;
    dvi)    G="-GDVI=1 -GMODE=2" ;;
    *) echo "unknown config $cfg"; exit 2 ;;
  esac
  export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR_BASE:-$CARCILATOR_TARGET_ROOT/oss-hdmi-util}-$cfg
  # shellcheck disable=SC2086
  taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} ${HDMI_UTIL_DEFS:-} $G -Mdir obj_$cfg --top-module tb -Wno-fatal \
    "$OUT/shell.sv" "$SRC"/*.sv "$HERE/tools/oss/rtl/tb_hdmi_util.sv" --rust-dep hdmi-carc="$HERE/crates/hdmi-carc" > build_$cfg.log 2>&1 \
    || { tail -40 build_$cfg.log; echo "OSS hdmi-util: FAIL (build $cfg)"; exit 1; }
  # runs of this build: name, plusargs, the exact rule set the sink must report, a pattern its verdict line must (or, prefixed !, must not) match
  case $cfg in
    hdmi)   RUNS="x:+SINK_DELAY=6:@B1:HDMI-B1" ;;
    hdmi2s) RUNS="clean:+SINK_DELAY=6:HDMI-A3 HDMI-I3:!pixel mismatches|audio sample mismatches|only [0-9]+ audio|expected 480 |no Audio Clock
reset:+SINK_AT_RESET:HDMI-A3 HDMI-I3 HDMI-P2:frame 0 has 481 lines" ;;
    dvi)    RUNS="dvi:+SINK_DELAY=6::HDMI E2E PASS" ;;
  esac
  while IFS= read -r run; do
    [ -n "$run" ] || continue
    name=${run%%:*}; rest=${run#*:}; args=${rest%%:*}; rest=${rest#*:}; expect=${rest%%:*}; pat=${rest#*:}
    set +e
    timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj_$cfg/Vtb $args +HDMI_PER_RULE=${PER_RULE:-3} > run_${cfg}_$name.log 2>&1
    rc=$?
    set -e
    got=$(grep -h "^HDMI RULES" run_${cfg}_$name.log | sed -E 's/^HDMI RULES \[[^]]*\] ?//')
    echo "--- $cfg/$name (rc=$rc) rules: [$got] expected: [$expect]"
    grep -E "^HDMI E2E" run_${cfg}_$name.log | cut -c1-500 | head -3
    if [ $rc -ne 0 ]; then fail=1; fi
    case $expect in
      @*) id=${expect#@}; case " $got " in *" HDMI-$id "*) ;; *) fail=1 ;; esac ;;   # the finding must be among the rules
      *) [ "$got" = "$expect" ] || fail=1 ;;
    esac
    case $pat in
      !*) if grep -E "^HDMI E2E" run_${cfg}_$name.log | grep -qE "${pat#!}"; then fail=1; fi ;;
      *)  if ! grep -E "^HDMI E2E" run_${cfg}_$name.log | grep -qE "$pat"; then fail=1; fi ;;
    esac
  done <<EOF
$RUNS
EOF
done
if [ $fail -eq 0 ]; then echo "OSS hdmi-util: PASS"; else echo "OSS hdmi-util: FAIL"; exit 1; fi
