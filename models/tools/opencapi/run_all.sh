#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build the OpenCAPI end-to-end testbench with Carcilator at each TL revision (r0 = TL 3.0 / DL 3.0, r1 = TL 3.1 / DL 3.1, r2 = TL 4.0 / DL 4.0) and run the Rust host
# (DL + TL + both rule checkers on the pins, crates/opencapi-carc) against the independent SV device (rtl/opencapi_ref: DLX + TLX + AFU memory):
#   clean     no fault, no wire error (also with +OC_PARITY error detection per lane and, at r1, +OC_SHORT short idle flits from the device): "OC E2E PASS", an empty "OC RULES" line, every request completed, no read data mismatch
#   wire      wire errors in both directions (random and chosen flit indexes), PASS again with NACKs and replays seen (replay works across the boundary)
#   fault     one SV device fault knob (tools/opencapi/faults.tsv): "OC E2E FAIL [tb.host]" and the line "OC RULES [tb.host] <ids>" is EXACTLY the injected defect's rule. The
#             testbench watchdog ("[tb]") and a missing verdict never count as a catch.
# Usage: tools/opencapi/run_all.sh [r0 r1 r2 ...]      (default: all revisions)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/ocapi2/out), CPUS (default 1-15,17-31), RUN_TIMEOUT (s, default 900), JOBS (parallel runs, default 4, at most 6),
#      SKIP_BUILD=1 (use the builds in OUT_ROOT; the SAME OUT_ROOT the build used), MEM_BYTES (address space cap per run), NREQ (host requests, default 120).
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/ocapi2/out}
CPUS=${CPUS:-1-15,17-31}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
JOBS=${JOBS:-4}
[ "$JOBS" -le 6 ] || JOBS=6
MEM_BYTES=${MEM_BYTES:-17179869184}
NREQ=${NREQ:-120}
RUN_US_LIMIT=${RUN_US_LIMIT:-150}
CONFIGS=("$@")
[ ${#CONFIGS[@]} -gt 0 ] || CONFIGS=(r0 r1 r2)
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"
rev_of() { echo "${1#r}"; }

if [ -z "${SKIP_BUILD:-}" ]; then
  for c in "${CONFIGS[@]}"; do
    "$HERE/tools/opencapi/build.sh" "$c" "$OUT_ROOT/$c" -G "REV=$(rev_of "$c")" -G "NREQ=$NREQ" > "$OUT_ROOT/build_$c.log" 2>&1 || { echo "BUILD FAILED $c (see $OUT_ROOT/build_$c.log)"; exit 1; }
  done
fi

# run entries: cfg|expect|plusargs|counters      expect: PASS or FAIL:<rule>
RUNS=()
for c in "${CONFIGS[@]}"; do
  RUNS+=("$c|PASS|+OC_SEED=1|completed>=$NREQ,mismatches=0,nacks=0,hits_h=0,hits_d=0")
  RUNS+=("$c|PASS|+OC_SEED=2 +OC_HIT_H=60,200,333 +OC_HIT_D=70,300,411|completed>=$NREQ,mismatches=0,nacks>=1,hits_h>=3,hits_d>=3")
  RUNS+=("$c|PASS|+OC_SEED=3 +OC_ERRS=6|completed>=$NREQ,mismatches=0,nacks>=1,hits_h>=1,hits_d>=1")
  RUNS+=("$c|PASS|+OC_SEED=4 +OC_HIT_H=45,46,47,48,49,50,51,52,53,54,55 +OC_HIT_D=80,81,82,83,84,85|completed>=$NREQ,mismatches=0,nacks>=1")
  RUNS+=("$c|PASS|+OC_SEED=5 +OC_PARITY +OC_HIT_H=60,200 +OC_HIT_D=70,300|completed>=$NREQ,mismatches=0,nacks>=1,hits_h>=2,hits_d>=2")
  if [ "$(rev_of "$c")" = 1 ]; then
    RUNS+=("$c|PASS|+OC_SEED=8 +OC_PMP +OC_PMREQ=300:2,1200:1,2600:2,4200:3 +OC_RECAL=400|completed>=$NREQ,mismatches=0,n_width>=4,n_recal>=3")
    RUNS+=("$c|PASS|+OC_SEED=9 +OC_PMP +OC_PMREQ=200:2,900:1 +OC_RECAL=250 +OC_HIT_H=60,200,333 +OC_HIT_D=70,300,411|completed>=$NREQ,mismatches=0,n_width>=2,n_recal>=3,nacks>=1")
    RUNS+=("$c|PASS|+OC_SEED=6 +OC_SHORT +OC_PARITY +OC_ERRS=4|completed>=$NREQ,mismatches=0,nacks>=1")
    RUNS+=("$c|PASS|+OC_SEED=7 +OC_SHORT +OC_HIT_H=60,200,333 +OC_HIT_D=70,300,411|completed>=$NREQ,mismatches=0,nacks>=1,hits_h>=3,hits_d>=3")
  fi
  while IFS=$'\t' read -r name rule svf svaf extra revs; do
    case "$name" in '#'*|'') continue ;; esac
    case " $revs " in *" $(rev_of "$c") "*) ;; *) continue ;; esac
    [ "$extra" = "-" ] && extra=""
    RUNS+=("$c|FAIL:$rule|+OC_SEED=1 +OC_SVF=$svf +OC_SVAF=$svaf $extra|")
  done < "$HERE/tools/opencapi/faults.tsv"
done

# judge one run: prints "<verdict> <detail>"
judge() {
  local out=$1 expect=$2 counters=$3 line rules
  line=$(grep -E '^OC E2E (PASS|FAIL) \[tb\.host\]' "$out" | head -1)
  if [ -z "$line" ]; then echo "NOVERDICT (watchdog, timeout or crash: never a catch)"; return; fi
  rules=$(grep -E '^OC RULES \[tb\.host\]' "$out" | head -1 | sed -E 's/^OC RULES \[tb\.host\] ?//')
  if [ "$expect" = PASS ]; then
    case "$line" in *"E2E PASS"*) ;; *) echo "WRONG expected PASS, got: $line"; return ;; esac
    [ -z "$rules" ] || { echo "WRONG PASS with rules [$rules]"; return; }
    local kv k op v got
    for kv in ${counters//,/ }; do
      case "$kv" in *">="*) k=${kv%%>=*}; op=">="; v=${kv##*>=} ;; *"="*) k=${kv%%=*}; op="="; v=${kv##*=} ;; *) continue ;; esac
      got=$(echo "$line" | grep -oE "(^| )$k=[0-9]+" | head -1 | sed -E 's/.*=//')
      [ -n "$got" ] || { echo "WRONG counter $k missing"; return; }
      if [ "$op" = ">=" ]; then [ "$got" -ge "$v" ] || { echo "WRONG counter $k=$got < $v"; return; }; else [ "$got" -eq "$v" ] || { echo "WRONG counter $k=$got != $v"; return; }; fi
    done
    echo "OK"
  else
    local want=${expect#FAIL:}
    case "$line" in *"E2E FAIL"*) ;; *) echo "WRONG expected FAIL:$want, got PASS"; return ;; esac
    if [ "$rules" = "$want" ]; then echo "OK caught by exactly $want"; else echo "WRONG rules [$rules], wanted exactly [$want]"; fi
  fi
}

one() {
  local idx=$1 entry=$2 cfg expect args counters out verdict
  IFS='|' read -r cfg expect args counters <<< "$entry"
  out="$OUT_ROOT/$cfg/run_$idx.log"
  # shellcheck disable=SC2086
  taskset -c "$CPUS" prlimit --as="$MEM_BYTES" -- timeout "$RUN_TIMEOUT" "$OUT_ROOT/$cfg/obj/Vtb" $args +OC_RUN_US=$RUN_US_LIMIT > "$out" 2>&1
  verdict=$(judge "$out" "$expect" "$counters")
  echo "$verdict | $cfg $expect $args" >> "$SUMMARY"
}

i=0
for e in "${RUNS[@]}"; do
  i=$((i + 1))
  one "$i" "$e" &
  while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do wait -n; done
done
wait
total=$(wc -l < "$SUMMARY"); ok=$(grep -c '^OK' "$SUMMARY"); passes=$(grep -c '^OK |' "$SUMMARY"); caught=$(grep -c '^OK caught' "$SUMMARY")
grep -v '^OK' "$SUMMARY" | head -40
echo "opencapi run_all: $total runs, $ok ok ($passes PASS runs, $caught fault runs caught by exactly their own rule), $((total - ok)) wrong"
[ "$total" -gt 0 ] && [ "$ok" -eq "$total" ]
