#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Build and run every periph end-to-end testbench under Carcilator and check the outcome lines.
# Usage: tools/periph/run_all.sh [config-or-run-name ...]      (default: all)
# Env: OUT_ROOT (default /mnt/bulk/carc-scratch-models/periph/out), CPUS (default 1-2), RUN_TIMEOUT (per run, default 300 s), SHARD_K / SHARD_N
# One build per CONFIG (a testbench with its build-time parameters); the RUNS of a config differ only by plusargs (RTL and model fault
# selection are plusargs, so a fault run needs no rebuild). Outcomes:
#   PASS            the final "<P> E2E PASS" line, no VIOLATION line, no "E2E FAIL"
#   PASSARB         as PASS, and a controller's PASS line reports arb_lost >= 1: an arbitration test must prove that an arbitration was lost
#                   (a run in which no controller ever lost one passes the protocol checks vacuously and FAILS this gate)
#   PASSNOARB       negative control of PASSARB: a PASS whose line reports arb_lost=0, which the PASSARB gate must reject
#   PASSV:<RULE-ID> as PASS, and the stimulus-line monitor (tb.mon_in) reported that rule (the injected, expected defect)
#   FAIL:<RULE-ID>  "<P> E2E FAIL" and a "VIOLATION [..] <RULE-ID>" line: the checker caught the injected fault by that rule
#   ONLY:<RULE-ID>[:<also>]  as FAIL:, and no other rule than <RULE-ID> and the comma-separated cascade rules <also> is reported (the SD negatives)
#   FAILSB          "<P> E2E FAIL [" a scoreboard mismatch (the model compared the RTL against its reference and disagreed)
# "FAIL and no PASS" alone is never enough for a fault run: a hang or an unrelated failure must not count as a catch.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
OUT_ROOT=${OUT_ROOT:-/mnt/bulk/carc-scratch-models/periph/out}
RUN_TIMEOUT=${RUN_TIMEOUT:-300}
CPUS=${CPUS:-1-2}
mkdir -p "$OUT_ROOT"
SUMMARY="$OUT_ROOT/summary.txt"
: > "$SUMMARY"

# name | protocol | build-time parameters
CONFIGS=(
  "i2c_rtl|i2c|-G MODE=1 -G HZ=400000 -G N=60"
  "i2c_rtl_std|i2c|-G MODE=0 -G HZ=100000 -G N=30 -G GC=1 -G STRETCH_CYC=2000"
  "i2c_multi|i2c|-G MODE=2 -G HZ=1000000 -G NCTRL=2 -G N=40"
  "i2c_eeprom|i2c|-G MODE=1 -G TGT=2 -G SCRIPT=1 -G N=10"
  "i2c_model|i2c|-G MODE=1 -G TGT=1 -G N=40 -G GC=1 -G STRETCH_PS=4000000"
  "i2c_rctrl|i2c|-G MODE=1 -G HZ=400000 -G TGT=2 -G CTRL=1 -G N=8 -G STRETCH_PS=0"
  "i2c_rctrl256|i2c|-G MODE=1 -G HZ=400000 -G TGT=3 -G CTRL=1 -G N=6"
  "i2c_hs|i2c|-G MODE=1 -G HZ=400000 -G HS=1 -G N=40"
  "i2c_hs400|i2c|-G MODE=1 -G HZ=400000 -G HS=2 -G N=30"
  "i2c_hs_multi|i2c|-G MODE=1 -G HZ=400000 -G HS=1 -G NCTRL=2 -G N=30"
  "i2c_hs_model|i2c|-G MODE=1 -G TGT=1 -G HS=1 -G N=30"
  "spi_m0|spi|-G MODE=0 -G N=60"
  "spi_m1|spi|-G MODE=1 -G N=40"
  "spi_m2|spi|-G MODE=2 -G N=40"
  "spi_m3|spi|-G MODE=3 -G N=40"
  "spi_flash|spi|-G MODE=0 -G TGT=1 -G SCRIPT=1 -G N=6 -G HALF_PS=20000"
  "spi_flash_wp|spi|-G MODE=0 -G TGT=1 -G SCRIPT=3 -G N=3 -G HALF_PS=20000 -G SRP=1"
  "spi_flash_hold|spi|-G MODE=0 -G TGT=1 -G SCRIPT=4 -G N=6 -G HALF_PS=20000"
  "spi_flash_ext|spi|-G MODE=0 -G TGT=1 -G SCRIPT=2 -G HALF_PS=20000"
  "uart_n81|uart|-G DIV=160 -G DATA_BITS=8 -G PARITY=0 -G STOP=1 -G N=60 -G GAP_MAX=1"
  "uart_e71|uart|-G DIV=160 -G DATA_BITS=7 -G PARITY=2 -G STOP=1 -G N=60 -G GAP_MAX=2"
  "uart_o62|uart|-G DIV=96 -G DATA_BITS=6 -G PARITY=1 -G STOP=2 -G N=60 -G GAP_MAX=2"
  "u16550|u16550|-G DIV=2 -G N=12"
  "u16550_d3|u16550|-G DIV=3 -G N=20"
  "jtag_1|jtag|-G DEVICES=1 -G N=8"
  "jtag_2|jtag|-G DEVICES=2 -G N=6"
  "sd_rust|sd|"
  "sd_sv_sd1|sd|-G HOST=1"
  "sd_sv_sd4|sd|-G HOST=1 -G BUS4=1"
  "sd_sv_sd4hc|sd|-G HOST=1 -G BUS4=1 -G HC=1"
  "sd_sv_spi|sd|-G HOST=1 -G SPI=1"
  "sd_sv_spihc|sd|-G HOST=1 -G SPI=1 -G HC=1 -G CRC_ON=1"
)

# config | expect | plusargs
RUNS=(
  "i2c_rtl|PASS|"
  "i2c_rtl|FAILSB|+FAULT=1"
  "i2c_rtl|FAILSB|+FAULT=2"
  "i2c_rtl|FAIL:I2C-T8|+FAULT=3"
  "i2c_rtl|FAIL:I2C-T3|+I2C_FAULT=tlow"
  "i2c_rtl|FAIL:I2C-T4|+I2C_FAULT=thigh"
  "i2c_rtl|FAIL:I2C-T2|+I2C_FAULT=thdsta"
  "i2c_rtl|FAIL:I2C-T1|+I2C_FAULT=tsusta"
  "i2c_rtl|FAIL:I2C-T9|+I2C_FAULT=tsusto"
  "i2c_rtl|FAIL:I2C-T10|+I2C_FAULT=tbuf"
  "i2c_rtl|FAIL:I2C-T5|+I2C_FAULT=tsudat"
  "i2c_rtl_std|PASS|"
  "i2c_multi|PASS|"
  "i2c_multi|PASS|+I2C_SEED=5"
  "i2c_eeprom|PASS|"
  "i2c_model|PASS|"
  "i2c_rctrl|PASS|"
  "i2c_rctrl|FAILSB|+FAULT=1"
  "i2c_rctrl|FAILSB|+FAULT=2"
  "i2c_rctrl|FAIL:I2C-T9|+FAULT=3"
  "i2c_rctrl|FAIL:I2C-T10|+FAULT=4"
  "i2c_rctrl|FAIL:I2C-T2|+FAULT=5"
  "i2c_rctrl|FAIL:I2C-T1|+FAULT=6"
  "i2c_rctrl|FAIL:I2C-T3|+FAULT=7"
  "i2c_rctrl|FAIL:I2C-T4|+FAULT=8"
  "i2c_rctrl256|PASS|"
  "i2c_hs|PASS|"
  "i2c_hs|PASS|+I2C_SEED=5"
  "i2c_hs|FAIL:I2C-T6|+FAULT=4"
  "i2c_hs|FAIL:I2C-P4|+FAULT=5"
  "i2c_hs|FAIL:I2C-T11|+I2C_FAULT=hsratio"
  "i2c_hs|FAIL:I2C-P8|+I2C_FAULT=hscode2"
  "i2c_hs|FAIL:I2C-T3|+I2C_FAULT=hsstay"
  "i2c_hs400|PASS|"
  "i2c_hs_multi|PASSARB|"
  "i2c_hs_multi|PASSARB|+I2C_SEED=5"
  "i2c_hs|PASSNOARB|"
  "i2c_hs_multi|FAIL:I2C-T11|+I2C_FAULT=hsratio"
  "i2c_hs_multi|FAIL:I2C-P8|+I2C_FAULT=hscode2"
  "i2c_hs_model|PASS|"
  "spi_m0|PASS|"
  "spi_m0|FAILSB|+FAULT=1"
  "spi_m0|FAIL:SPI-T7|+FAULT=2"
  "spi_m0|FAIL:SPI-T8|+FAULT=3"
  "spi_m0|FAIL:SPI-T1|+SPI_FAULT=tslch"
  "spi_m0|FAIL:SPI-T3|+SPI_FAULT=tchsh"
  "spi_m0|FAIL:SPI-T4|+SPI_FAULT=tshsl"
  "spi_m0|FAIL:SPI-S1|+SPI_FAULT=cpol"
  "spi_m1|PASS|"
  "spi_m2|PASS|"
  "spi_m3|PASS|"
  "spi_flash|PASS|"
  "spi_flash|FAIL:SPI-T12|+SPI_FAULT=tclqx"
  "spi_flash|FAIL:SPI-T11|+SPI_FAULT=tshch"
  "spi_flash_wp|PASS|"
  "spi_flash_wp|FAIL:SPI-T14|+SPI_FAULT=wp_hold"
  "spi_flash_wp|FAIL:SPI-T13|+SPI_FAULT=wp_setup"
  "spi_flash_hold|PASS|"
  "spi_flash_hold|FAILSB|+SPI_FAULT=nohold"
  "spi_flash_ext|PASS|"
  "spi_flash_ext|PASS|+SPI_PHASE=1 +SPI_IMAGE=$OUT_ROOT/flash_ext.img"
  "spi_flash_ext|PASS|+SPI_PHASE=2 +SPI_IMAGE=$OUT_ROOT/flash_ext.img"
  "spi_flash_ext|FAILSB|+SPI_PHASE=2"
  "uart_n81|PASS|"
  "uart_n81|PASS|+UART_PPM=25000"
  "uart_n81|PASS|+UART_PPM=-25000"
  "uart_n81|FAIL:UART-R4|+FAULT=2"
  "uart_n81|FAIL:UART-R3|+FAULT=4"
  "uart_n81|PASS|+UART_FAULT=break"
  "uart_e71|PASS|"
  "uart_e71|PASSV:UART-R2|+UART_FAULT=parity"
  "uart_e71|PASSV:UART-R1|+UART_FAULT=stop"
  "uart_e71|FAIL:UART-R2|+FAULT=1"
  "uart_e71|FAILSB|+FAULT=3"
  "uart_o62|PASS|"
  "u16550|PASS|"
  "u16550|FAIL:UART-S4|+FAULT=1"
  "u16550|FAIL:UART-S5|+FAULT=2"
  "u16550|FAIL:UART-S6|+FAULT=3"
  "u16550|FAIL:UART-S7|+FAULT=4"
  "u16550|FAIL:UART-S6|+FAULT=5"
  "u16550|FAIL:UART-S7|+FAULT=6"
  "u16550|FAILSB|+FAULT=7"
  "u16550|FAIL:UART-S6|+FAULT=8"
  "u16550|FAIL:UART-R4|+FAULT=9"
  "u16550|FAIL:UART-R3|+FAULT=10"
  "u16550|FAIL:UART-S5|+FAULT=11"
  "u16550|FAIL:UART-S4|+FAULT=12"
  "u16550_d3|PASS|"
  "u16550_d3|PASS|+UART_SEED=9"
  "jtag_1|PASS|"
  "jtag_1|FAILSB|+FAULT=1"
  "jtag_1|FAIL:JTAG-T6|+FAULT=2"
  "jtag_1|FAIL:JTAG-S1|+FAULT=3"
  "jtag_1|FAIL:JTAG-S3|+FAULT=4"
  "jtag_1|FAIL:JTAG-S2|+FAULT=5"
  "jtag_2|PASS|"
  "sd_rust|PASS|"
  "sd_rust|PASS|+SD_BUS4=1"
  "sd_rust|PASS|+SD_SPI=1"
  "sd_rust|PASS|+SD_SPI=1 +SD_CRC=1"
  "sd_rust|PASS|+SD_HC=1 +SD_BUS4=1"
  "sd_rust|PASS|+SD_SPI=1 +SD_HC=1 +SD_CRC=1"
  "sd_rust|PASS|+SD_FAT=16 +SD_BUS4=1"
  "sd_rust|PASS|+SD_FAT=16 +SD_SPI=1"
  "sd_rust|PASS|+SD_FAT=32 +SD_HC=1 +SD_BUS4=1"
  "sd_rust|PASS|+SD_FAT=32 +SD_HC=1 +SD_SPI=1"
  "sd_sv_sd1|PASS|"
  "sd_sv_sd4|PASS|"
  "sd_sv_sd4hc|PASS|"
  "sd_sv_spi|PASS|"
  "sd_sv_spihc|PASS|"
  "sd_sv_sd4|ONLY:SD-C1:SD-S3|+FAULT=1"
  "sd_sv_sd4|ONLY:SD-C2:SD-S3|+FAULT=2"
  "sd_sv_sd4|ONLY:SD-C5:|+FAULT=3"
  "sd_sv_sd4|ONLY:SD-D3:|+FAULT=4"
  "sd_sv_sd4|ONLY:SD-D2:|+FAULT=5"
  "sd_sv_sd4|ONLY:SD-D6:|+FAULT=6"
  "sd_sv_sd4|ONLY:SD-T2:|+FAULT=7"
  "sd_sv_sd4|ONLY:SD-T7:|+FAULT=8"
  "sd_sv_spihc|ONLY:SDP-C1:|+FAULT=9"
  "sd_sv_spihc|ONLY:SDP-C3:|+FAULT=10"
  "sd_sv_spihc|ONLY:SDP-D5:|+FAULT=11"
  "sd_sv_spihc|ONLY:SDP-D4:|+FAULT=12"
)
# the one-step faults of the SD host driver and card model: every one must be caught by exactly its own rule (tools/periph/sd_negs.txt is
# generated from periph::sd::Fault by crates/periph/tests/sd_rules.rs)
while IFS='|' read -r fname frule falso; do
  case "$fname" in ''|'#'*) continue ;; esac
  RUNS+=("sd_rust|ONLY:$frule:$falso|+SD_FAULT=$fname")
done < "$HERE/tools/periph/sd_negs.txt"

# arb_lost of the PASS lines of a log, the largest over the controllers (empty when there is no PASS line); gate_arb succeeds iff it is >= 1
arb_lost_of() { grep 'E2E PASS \[' "$1" | sed -n 's/.* arb_lost=\([0-9][0-9]*\) .*/\1/p' | sort -n | tail -1; }
gate_arb() { local n; n=$(arb_lost_of "$1"); [ -n "$n" ] && [ "$n" -ge 1 ]; }

declare -A BUILT
rc=0
want() { # does the filter select config $1 / run $2 ?
  [ $# -ge 0 ] || true
  if [ "${#FILTER[@]}" -eq 0 ]; then return 0; fi
  for f in "${FILTER[@]}"; do [ "$f" = "$1" ] || [ "$f" = "$2" ] && return 0; done
  return 1
}
FILTER=("$@")

build() {
  local name=$1
  [ -n "${BUILT[$name]:-}" ] && return "${BUILT[$name]}"
  local c proto opts
  for c in "${CONFIGS[@]}"; do
    IFS='|' read -r n p o <<< "$c"
    [ "$n" = "$name" ] && { proto=$p; opts=$o; }
  done
  # shellcheck disable=SC2086
  if "$HERE/tools/periph/build.sh" "$proto" "$name" "$OUT_ROOT/$name" $opts > "$OUT_ROOT/$name.build.log" 2>&1; then
    BUILT[$name]=0
  else
    echo "BUILD FAILED  $name (see $OUT_ROOT/$name.build.log)" | tee -a "$SUMMARY"
    BUILT[$name]=1
  fi
  return "${BUILT[$name]}"
}

i=0
for r in "${RUNS[@]}"; do
  IFS='|' read -r name expect args <<< "$r"
  i=$((i + 1))
  tag="$name.$i"
  want "$name" "$tag" || continue
  # SHARD_K / SHARD_N: run only every SHARD_N-th run (parallel shards need their own OUT_ROOT and PERIPH_TARGET_PFX)
  if [ -n "${SHARD_N:-}" ] && [ $((i % SHARD_N)) -ne "${SHARD_K:-0}" ]; then continue; fi
  if ! build "$name"; then rc=1; continue; fi
  log="$OUT_ROOT/$tag.run.log"
  # the persistence image of the flash feature script starts from nothing in phase 1 (a stale image would make phases 1 and 2 pass vacuously)
  case "$args" in *SPI_PHASE=1*) rm -f "$OUT_ROOT/flash_ext.img" ;; esac
  # shellcheck disable=SC2086
  (cd "$OUT_ROOT/$name" && taskset -c "$CPUS" timeout "$RUN_TIMEOUT" ./obj/Vtb $args) > "$log" 2>&1
  case "$expect" in
    PASS)
      # the violations of the stimulus-line monitor (tb.mon_in) are the injected defects of the stimulus: only the DUT counts
      if grep -q "E2E PASS$" "$log" && ! grep -v "tb.mon_in" "$log" | grep -q "VIOLATION \[\|E2E FAIL"; then
        echo "ok   $tag [$args]: $(grep -m1 'E2E PASS \[' "$log" | cut -c1-120)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: expected PASS (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    PASSARB)
      if grep -q "E2E PASS$" "$log" && ! grep -v "tb.mon_in" "$log" | grep -q "VIOLATION \[\|E2E FAIL" && gate_arb "$log"; then
        echo "ok   $tag [$args]: PASS, a controller lost an arbitration (arb_lost=$(arb_lost_of "$log"))" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: expected PASS with arb_lost >= 1, got arb_lost='$(arb_lost_of "$log")' (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    PASSNOARB)
      if grep -q "E2E PASS$" "$log" && ! grep -v "tb.mon_in" "$log" | grep -q "VIOLATION \[\|E2E FAIL" && ! gate_arb "$log" && [ -n "$(arb_lost_of "$log")" ]; then
        echo "ok   $tag [$args]: PASS with arb_lost=$(arb_lost_of "$log"): the arbitration gate rejects this run (negative control)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: negative control expected a PASS with arb_lost=0 (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    PASSV:*)
      rule=${expect#PASSV:}
      if grep -q "E2E PASS$" "$log" && ! grep -v "tb.mon_in" "$log" | grep -q "VIOLATION \[\|E2E FAIL" && grep -q "VIOLATION \[tb.mon_in\] $rule " "$log"; then
        echo "ok   $tag [$args]: the DUT dropped the defective characters (PASS) and the stimulus monitor saw $rule" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: expected PASS with $rule on the stimulus line (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    FAILSB)
      if grep -q "E2E FAIL \[" "$log" && ! grep -q "E2E PASS$" "$log"; then
        echo "ok   $tag [$args]: scoreboard caught it: $(grep -m1 'E2E FAIL \[' "$log" | cut -c1-140)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: the scoreboard mismatch did not appear (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    ONLY:*)
      # the rule appears, no other rule does (except the listed cascade rules), and the run is not a PASS
      spec=${expect#ONLY:}; rule=${spec%%:*}; also=${spec#*:}
      allowed=" $rule $(echo "$also" | tr ',' ' ') "
      seen=$(grep -o "VIOLATION \[[^]]*\] [A-Z0-9-]*" "$log" | awk '{print $NF}' | sort -u | tr '\n' ' ')
      extra=""
      for r in $seen; do case "$allowed" in *" $r "*) ;; *) extra="$extra $r" ;; esac; done
      if grep -q "E2E FAIL" "$log" && ! grep -q "E2E PASS$" "$log" && grep -q "VIOLATION \[[^]]*\] $rule " "$log" && [ -z "$extra" ]; then
        echo "ok   $tag [$args]: only $rule$([ -n "$also" ] && echo " (+ cascade $also)") caught: $(grep -m1 "VIOLATION \[[^]]*\] $rule " "$log" | cut -c1-120)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: want only $rule (+$also), saw [$seen] (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
    FAIL:*)
      rule=${expect#FAIL:}
      if grep -q "E2E FAIL" "$log" && grep -q "VIOLATION \[[^]]*\] $rule " "$log" && ! grep -q "E2E PASS$" "$log"; then
        echo "ok   $tag [$args]: $rule caught: $(grep -m1 "VIOLATION \[[^]]*\] $rule " "$log" | cut -c1-140)" | tee -a "$SUMMARY"
      else echo "FAIL $tag [$args]: $rule was NOT reported (see $log)" | tee -a "$SUMMARY"; rc=1; fi ;;
  esac
done
exit $rc
