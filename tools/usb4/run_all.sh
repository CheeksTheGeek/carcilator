#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every USB4 end-to-end configuration under Carcilator and check the outcome lines.
# Usage: tools/usb4/run_all.sh [config-name ...]        (default: all configs and all their runs)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/usb4tr/out), CPUS (default 1-15,17-31), PAR (parallel runs, default 6), RUN_TIMEOUT (per run, default 1800 s), RUN_MEM (address-space cap per run, default 8 GiB), SKIP_BUILD=1,
#      SEEDS (default 20: the number of seeds of the sweep runs), SWEEP=0 to leave the seed sweep out.
# One build per CONFIG (the Router RTL and the foreign module); the RUNS of a config differ only by plusargs. Outcomes:
#   PASS            the final "USB4 E2E PASS" line, no VIOLATION line, and every counter named in the run's last field positive in the PASS line (name>=N: at least N)
#   FAIL:<IDS>      "USB4 E2E FAIL" and the line "USB4 RULES [..] <ids>" lists EXACTLY the rule IDs given (space separated, sorted): the injected defect was caught by its own
#                   rule and by nothing else; a watchdog line is never a pass of a fault run
# Every run prints "match" or "MISMATCH" with both sets, and the script ends with a count.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/usb4tr/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-1800}
RUN_MEM=${RUN_MEM:-8589934592}        # address-space cap of every simulation run (prlimit --as)
CPUS=${CPUS:-1-15,17-31}
PAR=${PAR:-6}
SEEDS=${SEEDS:-20}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | build-time parameters (carcilator -G); the router RTL has none that change a run, the runs differ by plusargs
CONFIGS=(
  "base|"
  "long|"
)

BASE="routers>=3,drom_ok>=2,tunnels>=1,hot_plugs>=2,grants>=100"
# config | expect | plusargs | counters that must be positive in the PASS line (comma separated; empty: none)
RUNS=(
  "base|PASS|+USB4_PKTS=40|$BASE,pcie_ok>=80,tunneled>=100,nhi_bar>=100,nhi_irqs>=5,posts>=2,ptm>=3"
  "base|PASS|+USB4_BURST +USB4_PKTS=60|$BASE,pcie_ok>=120"
  "base|PASS|+USB4_BURST +USB4_CREDITS=2 +USB4_PKTS=60|$BASE,pcie_ok>=120"
  "base|PASS|+USB4_HOLD=70 +USB4_PKTS=10|$BASE,pcie_ok>=20,syncs>=2"
  "base|PASS|+USB4_SCEN=1 +USB4_PKTS=10|$BASE,pcie_ok>=40,tunnels>=2"
  "base|PASS|+USB4_SCEN=1 +USB4_NOACK +USB4_PKTS=10|routers>=3,drom_ok>=2,tunnels>=2,pcie_ok>=40,hp_retx>=2"
  "base|PASS|+USB4_SCEN=2|routers>=3,drom_ok>=2"
  "base|PASS|+USB4_SCEN=3 +STIM=2 +USB4_PKTS=10|$BASE,acks>=2"
  "base|PASS|+USB4_SCEN=3 +STIM=1 +USB4_NOACK +USB4_RETRY=2 +USB4_PKTS=10|$BASE,notif_retx>=2"
  "base|PASS|+USB4_SCEN=3 +STIM=1 +USB4_NOACK +USB4_PKTS=10|$BASE,notif_retx>=4"
  "base|PASS|+USB4_TUN=all +USB4_PKTS=24|$BASE,tunnels>=3,pcie_ok>=40,usb3_ok>=40,dp_ok>=60,aux_replies>=10,followups>=20,bw_nego>=2,itps>=8"
  "base|PASS|+USB4_BURST +USB4_INFLIGHT=64 +USB4_PKTS=120|$BASE,pcie_ok>=240,max_inflight>=16"
  "base|PASS|+USB4_BURST +USB4_CREDITS=2 +USB4_INFLIGHT=64 +USB4_PKTS=120|$BASE,pcie_ok>=240,max_inflight>=16"
  "base|PASS|+USB4_TUN=all +USB4_BURST +USB4_INFLIGHT=64 +USB4_PKTS=60|$BASE,tunnels>=3,pcie_ok>=100,usb3_ok>=100,dp_ok>=100,max_inflight>=16"
  "base|PASS|+USB4_TUN=usb3 +USB4_PKTS=40|$BASE,usb3_ok>=40,bw_nego>=2,itps>=8"
  "base|PASS|+USB4_TUN=usb3 +USB4_BURST +USB4_CREDITS=1 +USB4_PKTS=60|$BASE,usb3_ok>=60,bw_nego>=2,itps>=8"
  "base|FAIL:U4-U5|+FAULT=19 +USB4_TUN=usb3 +USB4_PKTS=12"
  "base|FAIL:U4-U6|+FAULT=21 +USB4_TUN=usb3 +USB4_PKTS=12"
  "base|FAIL:U4-U8|+FAULT=20 +USB4_TUN=usb3 +USB4_PKTS=12"
  "base|FAIL:U4-U7|+USB4_CMFAULT=1 +USB4_TUN=usb3 +USB4_PKTS=12"
  "base|FAIL:U4-U9|+USB4_TFAULT=15 +USB4_TUN=usb3 +USB4_PKTS=12"
  "base|FAIL:U4-U10|+USB4_TFAULT=14 +USB4_TUN=usb3 +USB4_PKTS=12"
  "base|PASS|+USB4_WAKE=1 +USB4_PKTS=10|$BASE,wakes>=1"
  "base|PASS|+USB4_WAKE=2 +USB4_PKTS=10|$BASE"
  "base|FAIL:U4-T8|+FAULT=22 +USB4_PKTS=10"
  "base|FAIL:U4-T9|+FAULT=24 +USB4_PKTS=10"
  "base|FAIL:U4-T11|+USB4_CMFAULT=2 +USB4_PKTS=10"
  "base|FAIL:U4-N10|+FAULT=25 +USB4_WAKE=2 +USB4_PKTS=10"
  "base|FAIL:U4-N11|+FAULT=26 +USB4_WAKE=1 +USB4_PKTS=10"
  "base|FAIL:U4-X5|+USB4_TFAULT=17 +USB4_PKTS=12"
  "base|FAIL:U4-X6|+USB4_TFAULT=16 +USB4_PKTS=12"
  "base|FAIL:U4-X8|+USB4_TFAULT=18 +USB4_PKTS=12"
  "base|FAIL:U4-X1|+USB4_TFAULT=1 +USB4_PKTS=12"
  "base|FAIL:U4-I4|+USB4_NFAULT=2 +USB4_PKTS=10"
  "base|FAIL:U4-I5|+USB4_NFAULT=1 +USB4_PKTS=10"
  "base|FAIL:U4-I6|+USB4_NFAULT=3 +USB4_PKTS=10"
  "base|FAIL:U4-I7|+USB4_NFAULT=4 +USB4_PKTS=10"
  "base|FAIL:U4-I8|+USB4_NFAULT=5 +USB4_PKTS=10"
  "base|FAIL:U4-I9|+USB4_NFAULT=6 +USB4_PKTS=10"
  "base|FAIL:U4-I10|+USB4_NFAULT=12 +USB4_PKTS=10"
  "base|FAIL:U4-I11|+USB4_NFAULT=8 +USB4_PKTS=10"
  "base|FAIL:U4-I12|+USB4_NFAULT=9 +USB4_PKTS=10"
  "base|FAIL:U4-I13|+USB4_NFAULT=10 +USB4_PKTS=10"
  "base|FAIL:U4-I14|+USB4_NFAULT=11 +USB4_PKTS=10"
  "base|FAIL:U4-X3|+USB4_TFAULT=2 +USB4_PKTS=12"
  "base|FAIL:U4-X2|+USB4_TFAULT=3 +USB4_PKTS=12"
  "base|FAIL:U4-X4|+USB4_TFAULT=4 +USB4_PKTS=12"
  "base|FAIL:U4-U2|+USB4_TFAULT=5 +USB4_TUN=usb3 +USB4_PKTS=12"
  "base|FAIL:U4-U3|+USB4_TFAULT=6 +USB4_TUN=usb3 +USB4_PKTS=12"
  "base|FAIL:U4-U1|+USB4_TFAULT=7 +USB4_TUN=usb3 +USB4_PKTS=12"
  "base|FAIL:U4-G2|+USB4_TFAULT=9 +USB4_TUN=dp +USB4_PKTS=12"
  "base|FAIL:U4-G3|+USB4_TFAULT=10 +USB4_TUN=dp +USB4_PKTS=12"
  "base|FAIL:U4-G4|+USB4_TFAULT=11 +USB4_TUN=dp +USB4_PKTS=12"
  "base|FAIL:U4-G5|+USB4_TFAULT=12 +USB4_TUN=dp +USB4_PKTS=16"
  "base|FAIL:U4-G1|+USB4_TFAULT=13 +USB4_TUN=dp +USB4_PKTS=12"
  "base|FAIL:U4-H1|+FAULT=1 +USB4_PKTS=10"
  "base|FAIL:U4-H3|+FAULT=2 +USB4_PKTS=10"
  "base|FAIL:U4-F2|+FAULT=3 +USB4_PKTS=10"
  "base|FAIL:U4-F1|+FAULT=4 +USB4_BURST +USB4_CREDITS=2 +USB4_PKTS=60"
  "base|FAIL:U4-F3|+FAULT=5 +USB4_PKTS=10"
  "base|FAIL:U4-F5|+FAULT=6 +USB4_HOLD=70 +USB4_PKTS=10"
  "base|FAIL:U4-C1|+FAULT=7"
  "base|FAIL:U4-C7|+FAULT=8"
  "base|FAIL:U4-C6|+FAULT=9"
  "base|FAIL:U4-N2|+FAULT=10 +USB4_SCEN=3 +STIM=1 +USB4_NOACK +USB4_PKTS=10"
  "base|FAIL:U4-O1|+FAULT=11"
  "base|FAIL:U4-N7|+FAULT=12"
  "base|FAIL:U4-N8|+FAULT=13 +USB4_SCEN=3 +STIM=2 +USB4_PKTS=10"
  "base|FAIL:U4-R2|+FAULT=14 +USB4_SCEN=2"
  "base|FAIL:U4-R4|+FAULT=15 +USB4_SCEN=2"
  "base|FAIL:U4-N6|+FAULT=16 +USB4_SCEN=1 +USB4_NOACK +USB4_PKTS=10"
  "base|FAIL:U4-O4|+FAULT=17"
  "base|FAIL:U4-F1|+FAULT=18 +USB4_BURST +USB4_CREDITS=2 +USB4_INFLIGHT=64 +USB4_PKTS=60"
)

if [ "${SWEEP:-1}" != 0 ]; then
  for s in $(seq 1 "$SEEDS"); do
    RUNS+=("base|PASS|+USB4_SEED=$s +USB4_PKTS=$((20 + s * 3))|$BASE,pcie_ok>=40")
  done
fi

# the four Router testbench (3-deep chain, two DP tunnels sharing bandwidth and a PCIe tunnel): PASS runs and the DP BW Allocation faults
LONG_BASE="routers>=4,drom_ok>=3,tunnels>=3,posts>=3,dp_bw>=6,hot_plugs>=3,pcie_ok>=30,dp_ok>=80,aux_replies>=10,ptm>=1,nhi_irqs>=5,followups>=20"
RUNS+=(
  "long|PASS|+USB4_PKTS=40|$LONG_BASE"
  "long|PASS|+USB4_BURST +USB4_CREDITS=2 +USB4_PKTS=60|$LONG_BASE,max_inflight>=16"
  "long|FAIL:U4-G6|+FAULT=27 +USB4_PKTS=12"
  "long|FAIL:U4-G7|+USB4_CMFAULT=3 +USB4_PKTS=12"
  "long|FAIL:U4-G8|+FAULT=28 +USB4_PKTS=12"
  "long|FAIL:U4-G8|+USB4_CMFAULT=5 +USB4_PKTS=12"
  "long|FAIL:U4-G9|+USB4_CMFAULT=4 +USB4_PKTS=12"
)
if [ "${SWEEP:-1}" != 0 ]; then
  for s in $(seq 1 "$SEEDS"); do
    RUNS+=("long|PASS|+USB4_SEED=$s +USB4_PKTS=$((20 + s * 2))|$LONG_BASE")
  done
fi

want=("$@")
selected() {
  [ ${#want[@]} -eq 0 ] && return 0
  for w in "${want[@]}"; do [ "$w" = "$1" ] && return 0; done
  return 1
}

# one run: writes "<line>" and the PASS / FAIL line to "$log.res"
do_run() {
  local name=$1 expect=$2 pargs=$3 need=$4 log=$5
  # shellcheck disable=SC2086
  (cd "$OUT_ROOT/$name" && prlimit --as="$RUN_MEM" -- timeout "$RUN_TIMEOUT" taskset -c "$CPUS" "$OUT_ROOT/$name/obj/Vtb" $pargs) > "$log" 2>&1
  local rules pass fail dog res
  rules=$(grep -m1 '^USB4 RULES' "$log" | sed 's/^USB4 RULES \[[^]]*\] *//')
  pass=$(grep -c '^USB4 E2E PASS' "$log"); fail=$(grep -c '^USB4 E2E FAIL' "$log"); dog=$(grep -c 'watchdog\|gave up' "$log")
  case "$expect" in
    PASS)
      if [ "$pass" = 1 ] && [ "$fail" = 0 ] && ! grep -q 'VIOLATION' "$log"; then
        res="match"
        local k min v
        for k in $(echo "$need" | tr ',' ' '); do
          min=1
          case "$k" in *'>='*) min=${k#*>=}; k=${k%%>=*} ;; esac
          v=$(grep -m1 '^USB4 E2E PASS' "$log" | grep -o " $k=[0-9]*" | head -1 | cut -d= -f2)
          if [ -z "$v" ] || [ "$v" -lt "$min" ]; then res="MISMATCH (counter $k='$v', must be >= $min)"; break; fi
        done
      else res="MISMATCH (expected PASS: pass=$pass fail=$fail rules='$rules')"; fi ;;
    FAIL:*)
      local ids=${expect#FAIL:}; ids=$(echo "$ids" | tr ',' ' ')
      if [ "$fail" = 1 ] && [ "$dog" = 0 ] && [ "$rules" = "$ids" ]; then res="match"; else res="MISMATCH (expected FAIL with rules '$ids': fail=$fail watchdog=$dog rules='$rules')"; fi ;;
  esac
  { echo "$name $pargs -> expect $expect: $res"; grep -m2 -E '^USB4 E2E (PASS|FAIL)' "$log" | sed 's/^/    /'; } > "$log.res"
}

n_ok=0; n_bad=0
for c in "${CONFIGS[@]}"; do
  name=${c%%|*}; args=${c#*|}
  selected "$name" || continue
  if [ -z "${SKIP_BUILD:-}" ]; then
    echo "== build $name ($args)" | tee -a "$SUMMARY"
    gargs=()
    for a in $args; do gargs+=("$a"); done
    # shellcheck disable=SC2086
    CPUS=$CPUS "$HERE/tools/usb4/build.sh" "$name" "$OUT_ROOT/$name" $args > "$OUT_ROOT/$name.build.log" 2>&1 || { echo "BUILD FAILED $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"; n_bad=$((n_bad+1)); continue; }
  fi
  logs=()
  for r in "${RUNS[@]}"; do
    IFS='|' read -r rc expect pargs need <<< "$r"
    [ "$rc" = "$name" ] || continue
    log="$OUT_ROOT/$name.$(echo "$pargs" | tr -c 'A-Za-z0-9=\n' '_').log"
    rm -f "$log.res"
    do_run "$name" "$expect" "$pargs" "$need" "$log" &
    logs+=("$log")
    while [ "$(jobs -rp | wc -l)" -ge "$PAR" ]; do wait -n; done
  done
  wait
  for log in "${logs[@]}"; do
    cat "$log.res" | tee -a "$SUMMARY"
    if head -1 "$log.res" | grep -q ': match$'; then n_ok=$((n_ok+1)); else n_bad=$((n_bad+1)); fi
  done
done
echo "runs matching their expectation: $n_ok, not: $n_bad" | tee -a "$SUMMARY"
[ "$n_ok" -gt 0 ] || { echo "no run executed (unknown config name or empty selection): failing" | tee -a "$SUMMARY" >&2; exit 1; }
[ "$n_bad" = 0 ]
