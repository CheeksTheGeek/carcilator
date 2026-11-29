#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Run the R-tile shell with rtl/rtile_ref under Carcilator: pio_smoke, dma_e2e and msix_pba, the interrupt / reset / tag programs of
# crates/ptile-carc/src/programs.rs (ptile_intx, ptile_flr, ptile_msix_vec, ptile_msi_off, ptile_msi, ptile_tag10), the Avalon-ST checker
# on (+RTILE_CHECK), TX ready jitter, all three segment modes, the composed and the fast path; then the fault runs, each of which must end
# with `RTILE-CHK <rule>`. Prints each run's result lines and exits non-zero if any run did not PASS (or a fault run did not fail with its rule).
# Usage: tools/rtile/run_all.sh <scratch dir> [x8] [x16] [x16w]      (default: all three)
# Env: CPUS (default 3), RTILE_BUILD_TARGET (Carcilator target dir prefix), FAULTS=0 skips the fault runs.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
MODES=${*:-x8 x16 x16w}
CPUS=${CPUS:-3}
fail=0
declare -A DIR
build() {  # tag cfg [TB_ARGS]
  local tag=$1 cfg=$2 args=${3:-}
  local d=$S/$tag
  if [ -n "${DIR[$tag]:-}" ]; then return 0; fi
  if ! TB_ARGS="$args" CARCILATOR_TARGET_DIR=${RTILE_BUILD_TARGET:-/mnt/bulk/carc-target/rtl}-$tag timeout 3000 "$HERE/tools/rtile/build.sh" "$cfg" "$d" > "$d.build.log" 2>&1; then
    echo "[$tag] BUILD FAILED (see $d.build.log)"; fail=1; return 1
  fi
  DIR[$tag]=$d
}
run() {  # label tag host plusargs... ; prints result lines, sets rc
  local label=$1 tag=$2 host=$3; shift 3
  local d=${DIR[$tag]:-}
  [ -n "$d" ] || { echo "[$label] no binary"; fail=1; return 1; }
  local log=$S/$label.run.log
  (cd "$d" && timeout 1800 taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=$host +RTILE_CHECK "$@" > "$log" 2>&1)
  rc=$?
  echo "[$label] exit $rc"
  grep -aE '^(PCIE4: (PASS|FAIL)|RTILE-CHK|RTILE: bridge)|X/Z|enumerated' "$log" | head -8 | sed 's/^/    /'
  return 0
}
expect_pass() {
  local log=$S/$1.run.log
  grep -aq '^PCIE4: PASS' "$log" && grep -aq '^RTILE-CHK: PASS' "$log" && [ "$rc" -eq 0 ] || fail=1
}
expect_fail() {  # label rule-regex
  local log=$S/$1.run.log
  if [ "$rc" -ne 0 ] && grep -aq "^PCIE4: FAIL.*$2" "$log" && ! grep -aq '^PCIE4: PASS' "$log"; then echo "    (expected failure naming '$2': seen)"
  else echo "    (expected a failure naming '$2': NOT seen)"; fail=1; fi
}
for m in $MODES; do
  cfg=$HERE/tools/rtile/samples/rtile_$m.json
  build "$m" "$cfg" || continue
  for path in composed fast; do
    for prog in pio_smoke dma_e2e msix_pba ptile_intx ptile_flr ptile_msix_vec ptile_msi_off; do
      l="$m-$prog-$path"
      run "$l" "$m" "$prog" +PCIE4_PATH=$path; expect_pass "$l"
    done
    l="$m-ptile_tag10-$path-t8"; run "$l" "$m" ptile_tag10 +PCIE4_PATH=$path +RTILE_WIDE_TAGS=1; expect_pass "$l"
    l="$m-ptile_tag10-$path-t9-prefix"; run "$l" "$m" ptile_tag10 +PCIE4_PATH=$path +RTILE_WIDE_TAGS=2 +RTILE_PREFIX=1; expect_pass "$l"
    l="$m-dma_e2e-$path-stall"; run "$l" "$m" dma_e2e +PCIE4_PATH=$path +RTILE_TX_STALL=7,3; expect_pass "$l"
  done
done
# multi-vector MSI (Multiple Message Capable 4): its own configuration
if [[ " $MODES " == *" x16 "* ]]; then
  build mv "$HERE/tools/rtile/samples/rtile_x16_mv.json" && for path in composed fast; do
    l="mv-ptile_msi-$path"; run "$l" mv ptile_msi +PCIE4_PATH=$path; expect_pass "$l"
  done
fi
if [ "${FAULTS:-1}" != 0 ] && [[ " $MODES " == *" x16w "* ]]; then
  cfg=$HERE/tools/rtile/samples/rtile_x16w.json
  # X on the application's tx_st0_hvalid_i
  build xvalid "$cfg" "--x-tx-valid-ns 8000" && { run xvalid xvalid dma_e2e; expect_fail xvalid 'RTILE-CHK RT-FR-08'; }
  # FLR guard: an application that never answers the FLR
  build noflr "$cfg" "--no-flr-done" && { run noflr noflr flr_only +PCIE4_FLR_TIMEOUT=5000; expect_fail noflr 'within 5000'; }
  # protocol faults of the application: each ends with its own rule ID (the reference application's +RTILE_FAULT=<n>, tools/rtile/faults.py; the x16w binary)
  for f in $(python3 -I "$HERE/tools/rtile/faults.py" --list); do
    tag=fault-$f
    { run "$tag" x16w "$(python3 -I "$HERE/tools/rtile/faults.py" --host "$f")" $(python3 -I "$HERE/tools/rtile/faults.py" --args "$f"); expect_fail "$tag" "RTILE-CHK $(python3 -I "$HERE/tools/rtile/faults.py" --rule "$f")"; }
  done
fi
exit $fail
