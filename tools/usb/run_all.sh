#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every usb end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/usb/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/usb/out), CPUS (default 2-3), RUN_TIMEOUT (per run, default 600 s),
#      SKIP_BUILD=1 (use the built models in OUT_ROOT).
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "USB E2E PASS" line, no VIOLATION line
#   FAIL:<IDS>      "USB E2E FAIL" and the line "USB RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted): the
#                   injected defect was caught by its own rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" (the expected and the observed sets agree) or "MISMATCH" with both, and the script ends with a count.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/usb/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-600}
CPUS=${CPUS:-2-3}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters
CONFIGS=(
  "fs8|"
  "fs16|-G WIDTH16=1"
  "hs8|-G HS=1"
  "hs16|-G HS=1 -G WIDTH16=1"
)

# config | expect | plusargs | counters that must be positive in the PASS line (comma separated key names; empty: none)
FEAT="nak,stall,halts,ctlw,intr,iso_out,iso_in"
HSFEAT="$FEAT,ping,nyet"
SUSP="suspend,resume,wakeup,resume_k_host,resume_k_dev"
RUNS=(
  "fs8|PASS||$FEAT"
  "fs8|PASS|+USB_SEED=7 +USB_SIZES=3,64,65,128,129,500|$FEAT"
  "fs8|PASS|+USB_SUSPEND|$FEAT,$SUSP"
  "fs8|FAIL:USB-P9|+FAULT=1"
  "fs8|FAIL:USB-X4|+FAULT=2"
  "fs8|FAIL:USB-X1|+FAULT=3"
  "fs8|FAIL:USB-P1|+FAULT=4"
  "fs8|FAIL:USB-L8|+FAULT=5"
  "fs8|FAIL:UTMI-U1|+FAULT=6"
  "fs16|PASS||$FEAT"
  "fs16|FAIL:USB-P9|+FAULT=1"
  "fs16|FAIL:USB-L8|+FAULT=5"
  "fs16|FAIL:UTMI-U1|+FAULT=6"
  "hs8|PASS||$HSFEAT"
  "hs8|PASS|+USB_SUSPEND|$HSFEAT,$SUSP,rechirp"
  "hs8|FAIL:USB-L18|+USB_SUSPEND +FAULT=7"
  "hs8|FAIL:USB-L19|+USB_SUSPEND +FAULT=8"
  "hs8|FAIL:USB-L17|+USB_SUSPEND +USB_HFAULT=1"
  "hs8|FAIL:USB-L20|+USB_SUSPEND +USB_HFAULT=2"
  "hs8|FAIL:USB-L10|+USB_SUSPEND +USB_HFAULT=3"
  "fs8|FAIL:USB-L18|+USB_SUSPEND +FAULT=7"
  "fs8|FAIL:USB-L19|+USB_SUSPEND +FAULT=8"
  "fs8|FAIL:USB-L10|+USB_SUSPEND +USB_HFAULT=3"
  "hs8|FAIL:USB-P9|+FAULT=1"
  "hs8|FAIL:USB-X4|+FAULT=2"
  "hs8|FAIL:USB-X1|+FAULT=3"
  "hs8|FAIL:USB-P1|+FAULT=4"
  "hs8|FAIL:USB-L8|+FAULT=5"
  "hs8|FAIL:UTMI-U1|+FAULT=6"
  "hs16|PASS||$HSFEAT"
  "hs16|PASS|+USB_SUSPEND|$HSFEAT,$SUSP,rechirp"
  "hs16|FAIL:USB-P9|+FAULT=1"
  "hs16|FAIL:USB-L8|+FAULT=5"
  "hs16|FAIL:UTMI-U1|+FAULT=6"
  "fs8|PASS|+USB_ZLP|$FEAT,zlp"
  "fs8|FAIL:USB-X12|+USB_ZLP +USB_HFAULT=4"
  "fs16|PASS|+USB_ZLP|$FEAT,zlp"
  "hs8|PASS|+USB_ZLP|$HSFEAT,zlp"
  "hs8|FAIL:USB-X12|+USB_ZLP +USB_HFAULT=4"
)

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; args=${c#*|}
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($args)" | tee -a "$SUMMARY"
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/usb/build.sh" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    log="$OUT_ROOT/$name.$(echo "$pargs" | tr -c 'A-Za-z0-9=\n' '_').log"
    # shellcheck disable=SC2086
    taskset -c "$CPUS" timeout "$RUN_TIMEOUT" "$OUT_ROOT/$name/obj/Vtb" $pargs > "$log" 2>&1
    rules=$(grep -m1 '^USB RULES' "$log" | sed 's/^USB RULES \[[^]]*\] *//')
    pass=$(grep -c '^USB E2E PASS' "$log"); fail=$(grep -c '^USB E2E FAIL' "$log"); dog=$(grep -c 'watchdog' "$log")
    case "$expect" in
      PASS)
        if [ "$pass" = 1 ] && [ "$fail" = 0 ] && ! grep -q 'VIOLATION' "$log"; then
          res="match"
          # the counters named in the 4th field must be positive: a feature that never ran proves nothing
          for k in $(echo "$need" | tr ',' ' '); do
            v=$(grep -m1 '^USB E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
            if [ -z "$v" ] || [ "$v" -le 0 ]; then res="MISMATCH (counter $k='$v', must be > 0)"; break; fi
          done
        else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
      FAIL:*)
        ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' ' ')
        if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
    esac
    line="$name $pargs -> expect $expect: $res"
    echo "$line" | tee -a "$SUMMARY"
    case "$res" in match) n_ok=$((n_ok+1)) ;; *) n_bad=$((n_bad+1)) ;; esac
    grep -m2 -E '^USB E2E (PASS|FAIL)' "$log" | sed 's/^/    /' | tee -a "$SUMMARY"
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_ok" -gt 0 ] || { echo "no run executed (unknown config name or empty selection): failing" | tee -a "$SUMMARY" >&2; exit 1; }
[ "$n_bad" = 0 ]
