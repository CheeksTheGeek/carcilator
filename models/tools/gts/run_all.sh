#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Run the GTS shell with rtl/gts_ref under Carcilator: pio_smoke, dma_e2e, msix_pba and the FLR / MSI-X vector programs of crates/ptile-carc/src/programs.rs, the checker on (+GTS_CHECK), TX
# backpressure and RX gaps, the composed and the fast path, in every mode; then the fault runs, each of which must end with `GTS-CHK <rule>`. Prints each run's result lines and exits
# non-zero if any run did not PASS (or a fault run did not fail with its rule).
# Usage: tools/gts/run_all.sh <scratch dir> [g4x8] [g4x4] [g3x4]      (default: all three)
# Env: CPUS (default 3), GTS_BUILD_TARGET (Carcilator target dir prefix), FAULTS=0 skips the fault runs, SKIP_BUILD=1 uses the binaries tools/gts/prebuild.sh made in the same <scratch dir>,
#      PREBUILD_LIST=<file> only records the builds.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
MODES=${*:-g4x8 g4x4 g3x4}
CPUS=${CPUS:-3}
fail=0
declare -A DIR
build() {  # tag cfg [TB_ARGS]
  local tag=$1 cfg=$2 args=${3:-}
  local d=$S/$tag
  if [ -n "${PREBUILD_LIST:-}" ]; then echo "$tag|$cfg|$args" >> "$PREBUILD_LIST"; return 1; fi
  if [ -n "${DIR[$tag]:-}" ]; then return 0; fi
  if [ "${SKIP_BUILD:-0}" = 1 ] && [ -x "$d/obj/Vtb" ]; then DIR[$tag]=$d; return 0; fi
  if ! TB_ARGS="$args" CARCILATOR_TARGET_DIR=${GTS_BUILD_TARGET:-/mnt/bulk/carc-target/ftile/carc-gts}-$tag timeout 3000 "$HERE/tools/gts/build.sh" "$cfg" "$d" > "$d.build.log" 2>&1; then
    echo "[$tag] BUILD FAILED (see $d.build.log)"; fail=1; return 1
  fi
  DIR[$tag]=$d
}
run() {  # label tag host plusargs... ; prints result lines, sets rc
  local label=$1 tag=$2 host=$3; shift 3
  local d=${DIR[$tag]:-}
  [ -n "$d" ] || { echo "[$label] no binary"; fail=1; return 1; }
  local log=$S/$label.run.log
  (cd "$d" && timeout 1800 prlimit --as=$((16*1024*1024*1024)) -- taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=$host +GTS_CHECK "$@" > "$log" 2>&1)
  rc=$?
  echo "[$label] exit $rc"
  grep -aE '^(PCIE4: (PASS|FAIL)|GTS-CHK)|X/Z|enumerated' "$log" | head -8 | sed 's/^/    /'
  return 0
}
expect_pass() {
  local log=$S/$1.run.log
  grep -aq '^PCIE4: PASS' "$log" && grep -aq '^GTS-CHK: PASS' "$log" && [ "$rc" -eq 0 ] || fail=1
}
expect_fail() {  # label rule-regex: the run fails naming the rule (exactly one distinct rule in the GTS-CHK lines) and prints no PASS verdict
  local log=$S/$1.run.log
  if [ "$rc" -ne 0 ] && grep -aq "^PCIE4: FAIL.*$2" "$log" && ! grep -aq '^PCIE4: PASS' "$log" && [ "$(grep -aoE 'GTS-CHK: GT-[A-Z]+-[0-9]+' "$log" | sort -u | wc -l)" = 1 ]; then
    echo "    (expected failure naming '$2' and no other rule: seen)"
  else echo "    (expected a failure naming '$2' and no other rule: NOT seen)"; fail=1; fi
}
for m in $MODES; do
  cfg=$HERE/tools/gts/samples/gts_$m.json
  build "$m" "$cfg" || continue
  for path in composed fast; do
    for prog in pio_smoke dma_e2e msix_pba ptile_flr ptile_msix_vec; do
      l="$m-$prog-$path"; run "$l" "$m" "$prog" +PCIE4_PATH=$path; expect_pass "$l"
    done
    l="$m-dma_e2e-$path-stall"; run "$l" "$m" dma_e2e +PCIE4_PATH=$path +GTS_TX_STALL=7,3; expect_pass "$l"
    l="$m-dma_e2e-$path-gap"; run "$l" "$m" dma_e2e +PCIE4_PATH=$path +GTS_RX_GAP=5,2; expect_pass "$l"
  done
done
if [ "${FAULTS:-1}" != 0 ]; then
  build g4x8 "$HERE/tools/gts/samples/gts_g4x8.json" || true
  # FLR guard: an application that never answers the FLR (the checker's bound shortened to 6000 cycles)
  build g4x8_noflr "$HERE/tools/gts/samples/gts_g4x8.json" "--no-flr-done" && { run noflr g4x8_noflr ptile_flr +PCIE4_PATH=composed +GTS_FLR_LIMIT=6000; expect_fail noflr 'GTS-CHK GT-FL-03'; }
  # TL7: X on the application's tvalid
  build g4x8_x "$HERE/tools/gts/samples/gts_g4x8.json" "--x-tx-valid-ns 8000" && { run xvalid g4x8_x dma_e2e +PCIE4_PATH=composed; expect_fail xvalid 'GTS-CHK GT-AX-07'; }
  for f in $(python3 -I "$HERE/tools/gts/faults.py" --list); do
    tag=fault-$f
    ftag=$(python3 -I "$HERE/tools/gts/faults.py" --tag "$f")
    [ "$ftag" = g4x8_noflr ] && continue
    { run "$tag" "$ftag" "$(python3 -I "$HERE/tools/gts/faults.py" --host "$f")" +PCIE4_PATH=composed $(python3 -I "$HERE/tools/gts/faults.py" --args "$f"); expect_fail "$tag" "GTS-CHK $(python3 -I "$HERE/tools/gts/faults.py" --rule "$f")"; }
  done
fi
exit $fail
