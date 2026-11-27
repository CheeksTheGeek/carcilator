#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# G-TL under Carcilator: build and run pio_smoke (rtl/pcie4_pio) and dma_e2e (rtl/pcie4_ref_ep) at the given widths with the
# CHK-TL checker on; prints each run's PCIE4/CHK-TL result lines and exits non-zero if any run did not PASS.
# Usage: tools/pcie4/run_all.sh <scratch dir> [widths...]   (default widths: 64 128 256)
# Env: STRADDLE=1 adds the straddled dma_e2e runs (pcie4_w512_straddle_refep.json: CQ + RC 4-TLP straddle,
#      pcie4_w512_straddle2_refep.json: CQ + RC 2-TLP + CC/RQ straddle enabled, pcie4_w256_straddle_refep.json: RC 256 straddle);
#      STRADDLE=only runs only those. CPUS (default 1-2).
#      PCIE4_PATH=fast|composed (default composed): the transport of decision TL2 (+PCIE4_PATH at run time, also for the
#      self-profile training run; the fast path's own build dirs end in _fast). PCIE4_ARGS: more plusargs for the run (e.g.
#      "+PCIE4_FAST_LATENCY=40 +PCIE4_FAST_CREDITS=4,32,2,4,4,32"). PCIE4_BUILD_TARGET: a Carcilator target dir prefix
#      (default: build.sh's), PCIE4_TMPDIR: TMPDIR for the builds.
# (Carcilator's self-profile trains each model with the run's own host program: the model reads +PCIE4_HOST from Rust, which
# Carcilator cannot see in the SV, so without --self-profile-args the training run has no host program.)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
WIDTHS=${*:-64 128 256}
STRADDLE=${STRADDLE:-0}
PSEL=${PCIE4_PATH:-composed}
case "$PSEL" in composed) SFX="" ;; fast) SFX=_fast ;; *) echo "PCIE4_PATH=$PSEL: want fast or composed"; exit 2 ;; esac
PARGS="+PCIE4_PATH=$PSEL ${PCIE4_ARGS:-}"
JOBS=()
if [ "$STRADDLE" != only ]; then
  for w in $WIDTHS; do
    JOBS+=("pio:pcie4_w$w.json:pio_smoke:$w" "ref_ep:pcie4_w${w}_refep.json:dma_e2e:$w")
  done
fi
if [ "$STRADDLE" = 1 ] || [ "$STRADDLE" = only ]; then
  JOBS+=("ref_ep:pcie4_w512_straddle_refep.json:dma_e2e:512s" "ref_ep:pcie4_w512_straddle2_refep.json:dma_e2e:512s2"
         "ref_ep:pcie4_w256_straddle_refep.json:dma_e2e:256s")
fi
fail=0
for t in "${JOBS[@]}"; do
  IFS=: read -r app cfg prog w <<< "$t"
  d=$S/$prog$w$SFX
  [ -n "${PCIE4_BUILD_TARGET:-}" ] && export CARCILATOR_TARGET_DIR=$PCIE4_BUILD_TARGET-$prog$w$SFX
  [ -n "${PCIE4_TMPDIR:-}" ] && { mkdir -p "$PCIE4_TMPDIR"; export TMPDIR=$PCIE4_TMPDIR; }
  if ! timeout 3000 "$HERE/tools/pcie4/build.sh" "$HERE/tools/pcie4/samples/$cfg" "$app" "$d" \
      --self-profile-args "+PCIE4_HOST=$prog $PARGS" > "$d.build.log" 2>&1; then
    echo "[$prog $w $PSEL] BUILD FAILED (see $d.build.log)"; fail=1; continue
  fi
  (cd "$d" && timeout 1800 taskset -c "${CPUS:-1-2}" ./obj/Vtb +PCIE4_HOST=$prog $PARGS +PCIE4_CHECK > run.log 2>&1)
  rc=$?
  echo "[$prog $w $PSEL] exit $rc"
  grep -E '^(PCIE4: (PASS|FAIL)|CHK-TL: (PASS|FAIL))|X/Z|enumerated' "$d/run.log" | sed 's/^/    /'
  # the binary is the one built from this config: the enumerated device ID is the config's PF0_DEVICE_ID
  dev=$(python3 -I -c "import json,sys; print(json.load(open(sys.argv[1]))['PF0_DEVICE_ID'].lower())" "$HERE/tools/pcie4/samples/$cfg")
  grep -q "enumerated 10ee:$dev," "$d/run.log" || { echo "    (device ID is not $dev: not this config's model)"; fail=1; }
  grep -q '^PCIE4: PASS' "$d/run.log" && grep -q '^CHK-TL: PASS' "$d/run.log" && [ $rc -eq 0 ] || fail=1
done
exit $fail
