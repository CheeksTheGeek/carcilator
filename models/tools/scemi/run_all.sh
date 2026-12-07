#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run the SCE-MI end-to-end testbenches under Carcilator and check the outcome lines.
# Usage: tools/scemi/run_all.sh [config-or-run-name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/scemi/out), CPUS (default 1-15,17-31), RUN_TIMEOUT (per run, default 300 s)
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs.
# Outcomes ("a timeout or a missing summary line never counts as a catch"):
#   PASS            every "E2E PASS" line expected, no "E2E FAIL", "SCEMI VIOLATIONS: 0", no WATCHDOG / HOST BLOCKED / HOST FAIL
#   PASSV:<IDS>     as PASS, but the run reported exactly the violations IDS (comma separated rule IDs; the injected misuse)
#   FAILV:<IDS>     the run reported exactly the violations IDS (comma separated; the injected fault was caught by its own rule and
#                   by the rules that rule's fault necessarily breaks too, each explained in docs/ref/scemi/README.md); the run may
#                   otherwise end in a watchdog (a faulty pipe usually wedges the host test). A timeout (rc 124) never counts.
#   SIG:<name>      the run is a PASS and its "sig=" value is recorded under <name>; every run of one name must print the same value
#                   (controlled time: what the DUT counts does not depend on how long the host takes)
#   FAILSB          "E2E FAIL" with a result mismatch (the host scoreboard caught a DUT defect) and no violation
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/scemi/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-300}
CPUS=${CPUS:-1-15,17-31}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | kind | build-time parameters
CONFIGS=(
  "pipe|pipe|"
  "pipe_badcfg|pipe|-G BAD_CFG=1"
  "macro|macro|"
  "macro_num|macro|-G BAD=1"
  "macro_phase|macro|-G BAD=2"
  "macro_ratio|macro|-G BAD=3"
  "macro_bind|macro|-G BAD=4"
  "macro_edge|macro|-G MIDEDGE=1"
  "func|func|"
)

# config | expect | expected PASS lines | plusargs
RUNS=(
  "pipe|PASS|2|"
  "pipe|PASS|1|+SCEMI_HOST=a +SCEMI_N=120"
  "pipe|PASS|1|+SCEMI_HOST=b +SCEMI_N=120"
  "pipe|PASS|2|+SCEMI_SEED=7 +SCEMI_N=60"
  "pipe|FAILSB|2|+SCEMI_RTLFAULT=1 +SCEMI_N=40"
  "pipe|PASSV:SCEMI-P-HDL-PAYLOAD|2|+SCEMI_XFAULT=1"
  "pipe|PASSV:SCEMI-P-HDL-SYNC|2|+SCEMI_XFAULT=2"
  "pipe|PASSV:SCEMI-P-DIR|2|+SCEMI_HOST=a,b,dir"
  "pipe|PASSV:SCEMI-P-HANDLE|2|+SCEMI_HOST=a,b,handle"
  "pipe|PASSV:SCEMI-P-ARG-COUNT|2|+SCEMI_HOST=a,b,args"
  "pipe|PASSV:SCEMI-P-USER-DATA|2|+SCEMI_HOST=a,b,udata"
  "pipe|PASSV:SCEMI-P-CB-CLEAR|2|+SCEMI_HOST=a,b,cbclear"
  "pipe|FAILV:SCEMI-P-ORDER|0|+SCEMI_ENGINE_FAULT=swap:tb.xa.req"
  "pipe|FAILV:SCEMI-P-EOM,SCEMI-P-FIG511,SCEMI-P-ORDER,SCEMI-P-SHAPE|0|+SCEMI_ENGINE_FAULT=drop:tb.xa.req"
  "pipe|FAILV:SCEMI-P-EOM|0|+SCEMI_ENGINE_FAULT=loseeom:tb.xa.req"
  "pipe|FAILV:SCEMI-P-EOM|0|+SCEMI_ENGINE_FAULT=eomearly:tb.xa.req"
  "pipe|FAILV:SCEMI-P-FIG511,SCEMI-P-SHAPE|0|+SCEMI_ENGINE_FAULT=ignoreeom:tb.xa.req"
  "pipe|PASS|2|+SCEMI_A_SLOW=300000 +SCEMI_MAXLEN=7 +SCEMI_N=12"
  "pipe|FAILV:SCEMI-P-DEFER-VIS,SCEMI-P-FIG511|0|+SCEMI_ENGINE_FAULT=leak:tb.xa.req +SCEMI_A_SLOW=300000 +SCEMI_MAXLEN=7 +SCEMI_N=12"
  "pipe|FAILV:SCEMI-P-IMM-VIS|0|+SCEMI_ENGINE_FAULT=hide:tb.xb.reqb"
  "pipe|FAILV:SCEMI-P-FIG511|0|+SCEMI_ENGINE_FAULT=nonotify:tb.xb.reqb"
  "pipe|FAILV:SCEMI-P-FIG511|0|+SCEMI_ENGINE_FAULT=extranotify:tb.xa.rsp"
  "pipe|FAILV:SCEMI-P-FIG511|0|+SCEMI_ENGINE_FAULT=wrongflush:tb.xa.req"
  "pipe|FAILV:SCEMI-P-FLUSH-DONE|0|+SCEMI_ENGINE_FAULT=flushearly:tb.xa.req"
  "pipe|FAILV:SCEMI-P-AUTOFLUSH|0|+SCEMI_ENGINE_FAULT=noautoflush:tb.xa.rsp"
  "pipe|FAILV:SCEMI-P-CAPACITY,SCEMI-P-FULL-ZERO|0|+SCEMI_ENGINE_FAULT=overcap:tb.xb.reqb"
  "pipe_badcfg|PASSV:SCEMI-P-CFG-BUF,SCEMI-P-CFG-THR,SCEMI-P-CFG-VIS|2|"
  # macro-based interface: clean runs (the signature of what controlled time makes independent of the host) ...
  "macro|SIG:ctime|1|"
  "macro|SIG:ctime|1|+SCEMI_HOST_DELAY=37"
  "macro|SIG:ctime|1|+SCEMI_SLOWSTALL=40"
  "macro|SIG:ctime|1|+SCEMI_HOST_DELAY=11 +SCEMI_SLOWSTALL=77"
  "macro|SIG:ctime2|1|+SCEMI_SEED=9 +SCEMI_N=40"
  # ReadyForCclock low through Creset: the edges are forced, the run is clean (its first absolute count differs by one tick from the runs above: not the same signature)
  "macro|PASS|1|+SCEMI_XFAULT=5"
  "macro|SIG:ctime2|1|+SCEMI_SEED=9 +SCEMI_N=40 +SCEMI_XFAULT=4 +SCEMI_NOREADY=1 +SCEMI_HOST_DELAY=5 +SCEMI_SLOWSTALL=9"
  # ... software misuse
  "macro|PASSV:SCEMI-M-IN-READY|1|+SCEMI_MISUSE=inready"
  "macro|PASSV:SCEMI-M-MSG-WIDTH|1|+SCEMI_MISUSE=width"
  "macro|PASSV:SCEMI-M-MSG-INDEX|1|+SCEMI_MISUSE=index"
  "macro|PASSV:SCEMI-M-BINDING|1|+SCEMI_MISUSE=bind"
  "macro|PASSV:SCEMI-M-PARAM-RO|1|+SCEMI_MISUSE=paramro"
  "macro|PASSV:SCEMI-M-PARAM-LATE|1|+SCEMI_MISUSE=paramlate"
  "macro|PASSV:SCEMI-M-VERSION|1|+SCEMI_MISUSE=version"
  "macro|PASSV:SCEMI-M-SEND-RX|1|+SCEMI_MISUSE=sendrx"
  # ... transactor faults
  "macro|PASSV:SCEMI-M-RDY-HOLD|1|+SCEMI_XFAULT=1"
  # ... infrastructure faults (one step each)
  "macro|FAILV:SCEMI-M-RDY-HOLD|0|+SCEMI_XFAULT=4 +SCEMI_NOREADY=1 +SCEMI_MI_FAULT=droptr"
  "macro|FAILV:SCEMI-M-RDY-DATA|0|+SCEMI_XFAULT=4 +SCEMI_NOREADY=1 +SCEMI_MI_FAULT=changedata"
  "macro|FAILV:SCEMI-M-IN-READY-PROP|0|+SCEMI_MI_FAULT=nonotify"
  "macro|FAILV:SCEMI-M-IN-READY-PROP|0|+SCEMI_MI_FAULT=extranotify"
  "macro|PASSV:SCEMI-M-CLK-RESET|1|+SCEMI_MI_FAULT=shortreset"
  "macro|FAILV:SCEMI-M-CLK-RESET|0|+SCEMI_MI_FAULT=resetagain"
  "macro|FAILV:SCEMI-M-CLK-ENABLE|0|+SCEMI_MI_FAULT=ignoreready +SCEMI_SLOWSTALL=40"
  "macro|FAILV:SCEMI-M-CLK-ENABLE|0|+SCEMI_MI_FAULT=stallearly +SCEMI_SLOWSTALL=40"
  "macro|FAILV:SCEMI-M-CLK-ENABLE,SCEMI-M-CLK-STOP,SCEMI-M-STAMP|0|+SCEMI_MI_FAULT=partialstop +SCEMI_SLOWSTALL=40"
  "macro|PASSV:SCEMI-M-CLK-DONTCARE|1|+SCEMI_MI_FAULT=careflags"
  "macro|FAILV:SCEMI-M-STAMP|0|+SCEMI_MI_FAULT=stampplus1"
  "macro|FAILV:SCEMI-M-CLK-FORCED|0|+SCEMI_XFAULT=5 +SCEMI_MI_FAULT=readyinreset"
  # ... elaboration errors of the infrastructure linker
  "macro_num|PASSV:SCEMI-M-CLK-NUM|1|"
  "macro_phase|PASSV:SCEMI-M-CLK-PHASE|1|"
  "macro_ratio|FAILV:SCEMI-M-CLK-RATIO|0|"
  "macro_bind|PASSV:SCEMI-M-CLK-BINDING|1|"
  "macro_edge|PASSV:SCEMI-M-CLK-ALIGN|1|"
  # function-based interface: clean runs and the run-time rules (the declaration rules are tools/scemi/lint_all.sh, called at the end)
  "func|PASS|1|"
  "func|PASS|1|+SCEMI_N=60 +SCEMI_SEED=3"
  "func|PASSV:SCEMI-F-SCOPE-EARLY|1|+SCEMI_FUNC_FAULT=scope_early"
  "func|PASSV:SCEMI-F-TASK-CTX|1|+SCEMI_FUNC_FAULT=task_ctx"
  "func|PASSV:SCEMI-F-NEST|1|+SCEMI_DEEP=1"
)

want() { [ $# -eq 0 ] && return 0; for w in "$@"; do case "$w" in "$CFG"|"$CFG:"*|"$RUNNAME") return 0 ;; esac; done; return 1; }

declare -A BUILT
declare -A SIGS
fail=0
n=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r CFG EXPECT NPASS PLUS <<< "$r"
  n=$((n+1))
  RUNNAME="$CFG#$n"
  if [ $# -gt 0 ]; then want "$@" || continue; fi
  if [ -z "${BUILT[$CFG]:-}" ]; then
    for c in "${CONFIGS[@]}"; do
      IFS='|' read -r cname ckind cargs <<< "$c"
      [ "$cname" = "$CFG" ] || continue
      echo "== build $cname" | tee -a "$SUMMARY"
      # shellcheck disable=SC2086
      CPUS=$CPUS "$HERE/tools/scemi/build.sh" "$ckind" "$cname" "$OUT_ROOT/$cname" $cargs > "$OUT_ROOT/$cname.build.log" 2>&1 || { echo "BUILD FAILED $cname (see $OUT_ROOT/$cname.build.log)" | tee -a "$SUMMARY"; fail=1; }
    done
    BUILT[$CFG]=1
  fi
  BIN="$OUT_ROOT/$CFG/obj/Vtb"
  LOG="$OUT_ROOT/$CFG.run$n.log"
  if [ ! -x "$BIN" ]; then echo "[$RUNNAME] NOBINARY $PLUS" | tee -a "$SUMMARY"; fail=1; continue; fi
  # shellcheck disable=SC2086
  timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$BIN" $PLUS > "$LOG" 2>&1
  rc=$?
  pass=$(grep -c "E2E PASS" "$LOG")
  efail=$(grep -c "E2E FAIL" "$LOG")
  viol=$(grep -c "^SCEMI VIOLATION " "$LOG")
  total=$(sed -n 's/^SCEMI VIOLATIONS: //p' "$LOG" | tail -1)
  bad=$(grep -c "SCEMI WATCHDOG\|SCEMI HOST BLOCKED\|SCEMI HOST FAIL" "$LOG")
  ids=$(grep "^SCEMI VIOLATION " "$LOG" | sed 's/^SCEMI VIOLATION \(SCEMI-[A-Z0-9-]*\).*/\1/' | sort -u | paste -sd, -)
  ok=0
  sig=""
  case "$EXPECT" in
    PASS) [ $rc -eq 0 ] && [ "$pass" -eq "$NPASS" ] && [ "$efail" -eq 0 ] && [ "${total:-x}" = "0" ] && [ "$bad" -eq 0 ] && ok=1 ;;
    PASSV:*) want_ids=${EXPECT#PASSV:}
             [ $rc -eq 0 ] && [ "$pass" -eq "$NPASS" ] && [ "$efail" -eq 0 ] && [ "$bad" -eq 0 ] && [ "$ids" = "$want_ids" ] && ok=1 ;;
    FAILV:*) want_ids=${EXPECT#FAILV:}
             [ $rc -ne 124 ] && [ "$ids" = "$want_ids" ] && ok=1 ;;
    SIG:*)   key=${EXPECT#SIG:}
             sig=$(sed -n 's/.*E2E PASS.* sig=\([0-9a-f]*\).*/\1/p' "$LOG" | head -1)
             if [ $rc -eq 0 ] && [ "$pass" -eq "$NPASS" ] && [ "$efail" -eq 0 ] && [ "${total:-x}" = "0" ] && [ "$bad" -eq 0 ] && [ -n "$sig" ]; then
               if [ -z "${SIGS[$key]:-}" ]; then SIGS[$key]=$sig; ok=1; elif [ "${SIGS[$key]}" = "$sig" ]; then ok=1; fi
             fi ;;
    FAILSB)  [ "$efail" -ge 1 ] && grep -q "E2E FAIL.*got crc" "$LOG" && [ "$viol" -eq 0 ] && ok=1 ;;
  esac
  if [ $ok -eq 1 ]; then st=OK; else st=BAD; fail=1; fi
  echo "[$RUNNAME] $st expect=$EXPECT rc=$rc pass=$pass efail=$efail viol=$viol ids=[$ids] bad=$bad sig=${sig:-} :: $PLUS" | tee -a "$SUMMARY"
done
# the declaration rules of the function-based interface (no simulation)
if [ $# -eq 0 ]; then
  CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/mnt/bulk/carc-target/scemi2} CPUS=$CPUS "$HERE/tools/scemi/lint_all.sh" | tee -a "$SUMMARY"
  [ "${PIPESTATUS[0]}" -eq 0 ] || fail=1
fi
if [ $fail -eq 0 ]; then echo "ALL OK" | tee -a "$SUMMARY"; else echo "FAILURES (see $SUMMARY)" | tee -a "$SUMMARY"; fi
exit $fail
