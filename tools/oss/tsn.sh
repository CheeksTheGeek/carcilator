#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Pilszje/TSN-NI (AGPL-3.0, SystemVerilog, a TSN network interface with Time-Aware Shaping: the 802.1Q 8.6.9 state machines Cycle Timer, List Execute, List Config, transmission selection and
# guard band): cloned at the pinned commit outside the repository, its own HDL/Makefile run UNMODIFIED with the Verilator of this machine (5.032; the README says it was written with 5.053).
# Read first (docs/ref/oss-tsn.md): HDL/Makefile and HDL/test.mk build every testbench with `verilator --binary` from the .f lists; the submodule HDL/taxi (git@github.com:Pilszje/taxi.git,
# needed only by the MAC targets) is not fetched. The targets that matter here are list_config, list_execute, cycle_timer_sm and transmission_selection_sm.
# What it does: `make <target>` for those four, the `list_config` testbench is run and its VCD is checked against IEEE 802.1Q-2022 8.6.9.3.1 (tools/oss/tsn_vcd.py, expected values computed from the rule text).
# The build needs the include directory EP/ (datatypes.svh is looked up there): passed as -IEP through the Makefile's own WNO variable on the command line; no file of the clone is edited.
# Usage: tools/oss/tsn.sh [out dir]      Prints `OSS tsn: <summary>`; exits 0 when the clone built and ran what the upstream build allows, 1 when the run itself failed.
set -u
. "$(dirname "$0")/common.sh"
PIN=96ba67884fce02460c4ef3c87ef7a934ee6100aa
OUT=${1:-$OSS/out/tsn}
mkdir -p "$OUT"
if [ -d "$OSS/TSN-NI/.git" ] && [ "$(git -C "$OSS/TSN-NI" rev-parse HEAD)" = "$PIN" ]; then :; else
  rm -rf "$OSS/TSN-NI"; git init -q "$OSS/TSN-NI"; git -C "$OSS/TSN-NI" remote add origin https://github.com/Pilszje/TSN-NI
  timeout 600 git -C "$OSS/TSN-NI" fetch -q --depth 1 origin "$PIN" && git -C "$OSS/TSN-NI" checkout -q FETCH_HEAD || { echo "OSS tsn: FAIL (clone)"; exit 1; }
fi
[ "$(git -C "$OSS/TSN-NI" rev-parse HEAD)" = "$PIN" ] || { echo "OSS tsn: FAIL (pin)"; exit 1; }
cd "$OSS/TSN-NI/HDL" || exit 1
WNO="-Wno-UNUSEDPARAM -Wno-PINCONNECTEMPTY -Wno-UNUSEDSIGNAL -Wno-UNDRIVEN -Wno-MODDUP -Wno-GENUNNAMED -Wno-SYNCASYNCNET -IEP"
built=""; failed=""
for t in list_config list_execute cycle_timer_sm transmission_selection_sm; do
  rm -rf obj_dir
  if taskset -c "$CPUS" timeout 900 make "$t" "WNO=$WNO" > "$OUT/make_$t.log" 2>&1; then
    built="$built $t"
    if [ "$t" = list_config ]; then
      mkdir -p vcd
      taskset -c "$CPUS" prlimit --as=8589934592 -- timeout 300 ./obj_dir/out > "$OUT/run_$t.log" 2>&1 || { echo "OSS tsn: FAIL (run of $t)"; exit 1; }
      cp vcd/list_config_sm_tb.vcd "$OUT/"
    fi
  else
    failed="$failed $t($(grep -m1 -E '^%Error' "$OUT/make_$t.log" | cut -c1-110))"
  fi
done
[ -f "$OUT/list_config_sm_tb.vcd" ] || { echo "OSS tsn: FAIL (no list_config run)"; exit 1; }
python3 -I "$HERE/tools/oss/tsn_vcd.py" "$OUT/list_config_sm_tb.vcd" | tee "$OUT/spec_check.txt"
echo "OSS tsn: built [$built ], upstream build failures [$failed ]; list_config spec check: $(tail -1 "$OUT/spec_check.txt")"
