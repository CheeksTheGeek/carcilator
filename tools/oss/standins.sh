#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Unit test of the behavioural stand-ins of tools/oss/rtl/standins (the generated IP of the public designs, written from the public product
# guides' interface descriptions) under Carcilator: tools/oss/rtl/standins/tb_standins.sv checks each against the function its source document
# describes, then the run is repeated with +NEG=<n> for every check n: the corrupted check must FAIL under its own id (the negative control of
# the checker). Usage: tools/oss/standins.sh [out dir]      Prints `OSS standins: PASS|FAIL`.
# Env: see common.sh.
set -eu
. "$(dirname "$0")/common.sh"
OUT=${1:-$OSS/out/standins}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
ST="$HERE/tools/oss/rtl/standins"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-standins}
cd "$OUT"
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile -Mdir obj --top-module tb -Wno-fatal \
  "$ST"/xpm_cdc.sv "$ST"/xpm_fifo.sv "$ST"/xpm_memory.sv "$ST"/oss_axil_xbar.sv "$ST"/oss_axil_cdc.sv "$ST"/oss_clocks.sv "$ST"/oss_ecc_axis.sv \
  "$ST"/oss_axil_regs.sv "$ST"/oss_cmac_core.sv "$ST"/oss_uartlite.sv "$ST"/tb_standins.sv > build.log 2>&1 || { tail -40 build.log; echo "OSS standins: FAIL (build)"; exit 1; }
set +e
timeout "${RUN_TIMEOUT:-300}" taskset -c "$CPUS" ./obj/Vtb > run.log 2>&1
rc=$?
set -e
grep -E "STANDIN" run.log | grep -v "CHK PASS" | tail -20
n=$(grep -c "^STANDIN-CHK PASS" run.log || true)
if [ $rc -ne 0 ] || ! grep -q "^STANDIN: PASS" run.log || [ "$n" -lt 20 ]; then
  grep "STANDIN-CHK FAIL" run.log || true
  echo "OSS standins: FAIL (rc=$rc, $n checks passed)"; exit 1
fi
# negative controls: every check, corrupted, must fail under its own id and fail the run
bad=0
for k in $(seq 1 "$n"); do
  set +e; timeout "${RUN_TIMEOUT:-300}" taskset -c "$CPUS" ./obj/Vtb +NEG=$k > neg_$k.log 2>&1; r=$?; set -e
  id=$(grep "^STANDIN-CHK PASS $k " run.log | cut -d' ' -f4-)
  if [ $r -eq 0 ] || ! grep -q "^STANDIN-CHK FAIL $k " neg_$k.log || grep -q "^STANDIN: PASS" neg_$k.log; then
    echo "negative control $k ($id): the corruption was not detected"; bad=1
  fi
done
if [ $bad -ne 0 ]; then echo "OSS standins: FAIL (negative controls)"; exit 1; fi
echo "standins: $n checks, $n negative controls detected"
echo "OSS standins: PASS"
