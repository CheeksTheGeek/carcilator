#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# alexforencich/verilog-i2c (rtl/i2c_master.v, MIT: I2C controller with AXI-Stream command / data ports) as the controller of our 24C02 EEPROM
# target model (crates/periph-carc I2cTarget) with the UM10204 bus checker (I2cMonitor): clone at the pinned commit, build under Carcilator with
# tools/oss/rtl/tb_vi2c.sv (page writes, ACK polling, random and sequential reads, wrapping page writes). The design is unmodified.
# Results: docs/ref/oss-vi2c.md.
# Usage: tools/oss/vi2c.sh [out dir]      Prints `OSS vi2c: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 1500).
set -eu
. "$(dirname "$0")/common.sh"
PIN=a65be4045e898a52e791c6ee71f8f79a7cd2e129
OUT=${1:-$OSS/out/vi2c}
oss_clone vi2c https://github.com/alexforencich/verilog-i2c "$PIN"
RTL=$OSS/vi2c/rtl
oss_shell_crates periph-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/periph/gen_shell.py" --proto i2c --out "$OUT/shell.sv"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-vi2c}
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb -Wno-fatal \
  "$OUT/shell.sv" "$RTL"/i2c_master.v "$HERE/tools/oss/rtl/tb_vi2c.sv" --rust-dep periph-carc="$HERE/crates/periph-carc" > build.log 2>&1 \
  || { tail -40 build.log; echo "OSS vi2c: FAIL (build)"; exit 1; }
# run p63: the design's own formula for 400 kHz (prescale = 100 MHz / (4 * 400 kHz) = 63, SCL 397 kHz), transactions back to back; run p68gap: prescale 68 (368 kHz)
# and 2 us of idle bus between transactions. Both must pass every data check; the checker rules each run must show are the documented findings
# of docs/ref/oss-vi2c.md (the set printed with +PERIPH_PER_RULE must be exactly the expected one).
fail=0
for run in "p63:+PRESCALE=63:I2C-P7 I2C-T10 I2C-T3" "p68gap:+PRESCALE=68 +GAP_NS=2000:I2C-P7"; do
  name=${run%%:*}; rest=${run#*:}; args=${rest%%:*}; expect=${rest#*:}
  set +e
  timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb $args +PERIPH_PER_RULE=2 > run_$name.log 2>&1
  rc=$?
  set -e
  got=$(grep -h "VIOLATION \[" run_$name.log | sed -E 's/.*VIOLATION \[[^]]*\] ([A-Za-z0-9-]+) .*/\1/' | sort -u | tr '\n' ' ' | sed 's/ $//')
  echo "--- $name (rc=$rc) rules: [$got] expected: [$expect]"
  grep -E "^I2C: |^I2C viol" run_$name.log | head -4
  if [ $rc -ne 0 ] || ! grep -q "^I2C: PASS" run_$name.log || [ "$got" != "$expect" ]; then fail=1; fi
done
if [ $fail -eq 0 ]; then echo "OSS vi2c: PASS"; else echo "OSS vi2c: FAIL"; exit 1; fi
