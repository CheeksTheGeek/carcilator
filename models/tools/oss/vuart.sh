#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# alexforencich/verilog-uart (rtl/uart.v, MIT: UART receiver + transmitter with AXI-Stream ports) against our UART link model
# (crates/periph-carc UartLink: stimulus with random gaps + scoreboard, UartMonitor on both lines): clone at the pinned commit, build under
# Carcilator with tools/oss/rtl/tb_vuart.sv (the receiver output is looped into the transmitter through a bench FIFO), run 200 bytes at
# 625 kBaud (100 MHz / 160), then again with a +2 % stimulus baud error (+UART_PPM). The design is unmodified. Results: docs/ref/oss-vuart.md.
# Usage: tools/oss/vuart.sh [out dir]      Prints `OSS vuart: PASS|FAIL`.
# Env: see common.sh; RUN_TIMEOUT (s, default 1500).
set -eu
. "$(dirname "$0")/common.sh"
PIN=1b867e53af738e4a8bc7c839ca2f1c07f40382dc
OUT=${1:-$OSS/out/vuart}
oss_clone vuart https://github.com/alexforencich/verilog-uart "$PIN"
RTL=$OSS/vuart/rtl
oss_shell_crates periph-carc
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
python3 -I "$HERE/tools/periph/gen_shell.py" --proto uart --out "$OUT/shell.sv"
export CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-$CARCILATOR_TARGET_ROOT/oss-vuart}
cd "$OUT"
# shellcheck disable=SC2086
taskset -c "$CPUS" "$CARC" --binary --build --no-self-profile ${OSS_CARC_ARGS:-} -Mdir obj --top-module tb -Wno-fatal \
  "$OUT/shell.sv" "$RTL"/uart.v "$RTL"/uart_rx.v "$RTL"/uart_tx.v "$HERE/tools/oss/rtl/tb_vuart.sv" --rust-dep periph-carc="$HERE/crates/periph-carc" > build.log 2>&1 \
  || { tail -40 build.log; echo "OSS vuart: FAIL (build)"; exit 1; }
fail=0
for run in "plain:" "ppm:+UART_PPM=20000"; do
  name=${run%%:*}; args=${run#*:}
  set +e
  timeout "${RUN_TIMEOUT:-1500}" taskset -c "$CPUS" prlimit --as=$((16 * 1024 * 1024 * 1024)) ./obj/Vtb $args > run_$name.log 2>&1
  rc=$?
  set -e
  echo "--- $name (rc=$rc)"
  grep -E "^UART|VIOLATION" run_$name.log | head -12
  if [ $rc -ne 0 ] || ! grep -q "^UART E2E PASS" run_$name.log; then fail=1; fi
done
if [ $fail -eq 0 ]; then echo "OSS vuart: PASS"; else echo "OSS vuart: FAIL"; exit 1; fi
