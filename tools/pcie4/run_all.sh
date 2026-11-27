#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# G-TL under Carcilator: build and run pio_smoke (rtl/pcie4_pio) and dma_e2e (rtl/pcie4_ref_ep) at the given widths with the
# CHK-TL checker on; prints each run's PCIE4/CHK-TL result lines and exits non-zero if any run did not PASS.
# Usage: tools/pcie4/run_all.sh <scratch dir> [widths...]   (default widths: 64 128 256)
# (Carcilator's self-profile trains each model with the run's own host program: the model reads +PCIE4_HOST from Rust, which
# Carcilator cannot see in the SV, so without --self-profile-args the training run has no host program.)
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
WIDTHS=${*:-64 128 256}
fail=0
for w in $WIDTHS; do
  for t in "pio:pcie4_w$w.json:pio_smoke" "ref_ep:pcie4_w${w}_refep.json:dma_e2e"; do
    IFS=: read -r app cfg prog <<< "$t"
    d=$S/$prog$w
    if ! timeout 3000 "$HERE/tools/pcie4/build.sh" "$HERE/tools/pcie4/samples/$cfg" "$app" "$d" \
        --self-profile-args +PCIE4_HOST=$prog > "$d.build.log" 2>&1; then
      echo "[$prog $w] BUILD FAILED (see $d.build.log)"; fail=1; continue
    fi
    (cd "$d" && timeout 1800 taskset -c "${CPUS:-1-2}" ./obj/Vtb +PCIE4_HOST=$prog +PCIE4_CHECK > run.log 2>&1)
    rc=$?
    echo "[$prog $w] exit $rc"
    grep -E '^(PCIE4: (PASS|FAIL)|CHK-TL: (PASS|FAIL))|X/Z|enumerated' "$d/run.log" | sed 's/^/    /'
    # the binary is the one built from this config: the enumerated device ID is the config's PF0_DEVICE_ID
    dev=$(python3 -I -c "import json,sys; print(json.load(open(sys.argv[1]))['PF0_DEVICE_ID'].lower())" "$HERE/tools/pcie4/samples/$cfg")
    grep -q "enumerated 10ee:$dev," "$d/run.log" || { echo "    (device ID is not $dev: not this config's model)"; fail=1; }
    grep -q '^PCIE4: PASS' "$d/run.log" && grep -q '^CHK-TL: PASS' "$d/run.log" && [ $rc -eq 0 ] || fail=1
  done
done
exit $fail
