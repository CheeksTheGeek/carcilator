#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# axipcie3 (AXI Bridge for PCI Express Gen3, PG194) under Carcilator: build each configuration (shell + rtl/xdma_ref bridge user + rtl/axipcie3_ref monitor), run
# the bridge host program on it, then the fault runs.
#   normal run:  PCIE4: PASS, CHK-TL: PASS, `A3: PASS` (the Rust port monitor, crates/axipcie3 chk) and `A3MON: armed` with no `A3MON-VIOLATION` (the SV monitor)
#   fault runs:  +A3_FAULT=<n> (a model fault of crates/axipcie3/src/fault.rs) and +MISUSE=<n> (a user fault): the Rust monitor must report EXACTLY the
#                fault's rule (`A3: VIOLATION <id>`), and the SV monitor nothing but that rule; a run that reports nothing is a failure
# Usage: tools/axipcie3/run_all.sh <scratch dir> [configs...]   (default: 64 128 256 512; a config is tools/axipcie3/samples/axipcie3_<name>.json)
# Env: CPUS (default 1-2), SEEDS (sweep seeds, default none), EXTRA_RUN (more plusargs), BUILD_ARGS, SKIP_BUILD=1 (reuse the builds in the SAME scratch dir),
#      FAULTS (default: all E2E-observable faults)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
CFGS=${*:-64 128 256 512}
fail=0
runs=0
# faults observable at the pins of the E2E bench: model faults (name) and user faults (MISUSE n -> rule)
# (RstAxiEarly, Cross4k and GlobalDisableIgnored are model faults that this bench cannot observe: axi_aresetn follows the link, which trains long after axi_ctl_aresetn;
#  a PCIe TLP never crosses 4 KB so no master burst does; the user design never sets Global Disable. They are caught by crates/axipcie3 tests/faults.rs.)
FAULTS=${FAULTS:-"ClkPeriod RstCtlEarly MstFixed MstNarrow StrobeHole BurstFixedOkay MissOkay IntOutUnmasked"}
run_one() { # <dir> <label> <expected rule or ''> <args...>
  local d=$1 label=$2 want=$3; shift 3
  (cd "$d" && timeout 1800 taskset -c "${CPUS:-1-2}" prlimit --as=$((16 * 1024 * 1024 * 1024)) -- ./obj/Vtb +PCIE4_HOST=xdma_bridge +PCIE4_CHECK +PCIE4_PATH=composed ${EXTRA_RUN:-} "$@" > "run_$label.log" 2>&1)
  local rc=$?
  runs=$((runs + 1))
  local armed pass a3got svgot ok=1
  armed=$(grep -c '^A3MON: armed' "$d/run_$label.log")
  a3got=$(grep -o '^A3: VIOLATION A3-[A-Z0-9-]*' "$d/run_$label.log" | awk '{print $3}' | sort -u | tr '\n' ' ')
  svgot=$(grep -o '^A3MON-VIOLATION A3-[A-Z0-9-]*' "$d/run_$label.log" | awk '{print $2}' | sort -u | tr '\n' ' ')
  [ "$armed" = 1 ] || { echo "  [$label] SV monitor not armed ($armed)"; ok=0; }
  if [ -z "$want" ]; then
    grep -q '^PCIE4: PASS' "$d/run_$label.log" && grep -q '^CHK-TL: PASS' "$d/run_$label.log" && grep -q '^A3: PASS' "$d/run_$label.log" && [ -z "$a3got" ] && [ -z "$svgot" ] && [ $rc -eq 0 ] || ok=0
  else
    [ "$a3got" = "$want " ] || { echo "  [$label] Rust monitor reported '$a3got', want exactly '$want'"; ok=0; }
    [ -z "$svgot" ] || [ "$svgot" = "$want " ] || { echo "  [$label] SV monitor reported '$svgot', want '$want' or nothing"; ok=0; }
  fi
  echo "[$label] exit $rc, Rust monitor: ${a3got:-none}, SV monitor: ${svgot:-none} -> $([ $ok = 1 ] && echo ok || echo FAILED)"
  [ $ok = 1 ] || fail=1
}
for c in $CFGS; do
  d=$S/$c
  if [ "${SKIP_BUILD:-0}" != 1 ] || [ ! -x "$d/obj/Vtb" ]; then
    mkdir -p "$d"
    if ! timeout 3000 "$HERE/tools/axipcie3/build.sh" "$HERE/tools/axipcie3/samples/axipcie3_$c.json" "$d" ${BUILD_ARGS:-} > "$d.build.log" 2>&1; then
      echo "[$c] BUILD FAILED (see $d.build.log)"; fail=1; continue
    fi
  fi
  run_one "$d" "$c.normal" ""
  for f in $FAULTS; do
    read -r n name rule < <(python3 -I "$HERE/tools/axipcie3/fault_index.py" "$f")
    run_one "$d" "$c.$name" "$rule" +A3_FAULT="$n"
  done
  # user faults: one MSI request held two cycles (A3-MSI-1), a vector beyond the enabled ones (A3-MSI-2)
  run_one "$d" "$c.misuse1" "A3-MSI-1" +MISUSE=1
  run_one "$d" "$c.misuse2" "A3-MSI-2" +MISUSE=2
  for s in ${SEEDS:-}; do
    run_one "$d" "$c.seed$s" "" +A3_SEED="$s"
  done
done
echo "axipcie3 E2E: $runs runs, $([ $fail = 0 ] && echo 'ALL PASS' || echo 'FAILURES')"
exit $fail
