#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Run the P-tile shell with rtl/ptile_ref under Carcilator: pio_smoke, dma_e2e and the interrupt programs (msix_pba, irq_check is a
# 4-vector Xilinx-reference program and is not run), the Avalon-ST checker on (+PTILE_CHECK), RX readyLatency at both extremes (0 and 27),
# TX ready jitter, both modes, the composed and the fast path; then the fault runs, each of which must end with `PTILE-CHK <rule>`.
# Prints each run's result lines and exits non-zero if any run did not PASS (or a fault run did not fail with its rule).
# Usage: tools/ptile/run_all.sh <scratch dir> [x16] [x8]      (default: x16 x8)
# Env: CPUS (default 3), PTILE_BUILD_TARGET (Carcilator target dir prefix), FAULTS=0 skips the fault runs.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
MODES=${*:-x16 x8}
CPUS=${CPUS:-3}
fail=0
declare -A DIR
build() {  # tag cfg [TB_ARGS]
  local tag=$1 cfg=$2 args=${3:-}
  local d=$S/$tag
  if [ -n "${DIR[$tag]:-}" ]; then return 0; fi
  if ! TB_ARGS="$args" CARCILATOR_TARGET_DIR=${PTILE_BUILD_TARGET:-/mnt/bulk/carc-target/ptl}-$tag timeout 3000 "$HERE/tools/ptile/build.sh" "$cfg" "$d" > "$d.build.log" 2>&1; then
    echo "[$tag] BUILD FAILED (see $d.build.log)"; fail=1; return 1
  fi
  DIR[$tag]=$d
}
run() {  # label tag host plusargs... ; prints result lines, sets rc
  local label=$1 tag=$2 host=$3; shift 3
  local d=${DIR[$tag]:-}
  [ -n "$d" ] || { echo "[$label] no binary"; fail=1; return 1; }
  local log=$S/$label.run.log
  (cd "$d" && timeout 1800 taskset -c "$CPUS" ./obj/Vtb +PCIE4_HOST=$host +PTILE_CHECK "$@" > "$log" 2>&1)
  rc=$?
  echo "[$label] exit $rc"
  grep -E '^(PCIE4: (PASS|FAIL)|PTILE-CHK)|X/Z|enumerated' "$log" | head -8 | sed 's/^/    /'
  return 0
}
expect_pass() {
  local log=$S/$1.run.log
  grep -q '^PCIE4: PASS' "$log" && grep -q '^PTILE-CHK: PASS' "$log" && [ "$rc" -eq 0 ] || fail=1
}
expect_pass_n() {  # label ports: every port ends with PCIE4: PASS and PTILE-CHK: PASS
  local log=$S/$1.run.log
  [ "$(grep -c '^PCIE4: PASS' "$log")" = "$2" ] && [ "$(grep -c '^PTILE-CHK: PASS' "$log")" = "$2" ] && [ "$rc" -eq 0 ] || { echo "    (expected $2 PASS lines of each kind)"; fail=1; }
}
expect_rp_hp() {  # label ports seg1: every port's Root Port saw the device's three error messages, the hot plug interface and the byte parity ports were on; seg1 = 1: TLPs the application started in segment 1
  local log=$S/$1.run.log
  [ "$(grep -ac 'PTILE: Root Port: error messages received ERR_COR 1 ERR_NONFATAL 1 ERR_FATAL 1, hot plug interface on, byte parity on' "$log")" = "$2" ] || { echo "    (expected the error messages, hot plug and byte parity on $2 port(s): NOT seen)"; fail=1; }
  if [ "$3" = 1 ]; then
    grep -aE 'PTILE: Root Port: .* [1-9][0-9]* TX TLP\(s\) and [0-9]+ RX TLP\(s\) started in segment 1 \(2 segments\)' "$log" > /dev/null || { echo "    (expected TLPs started in segment 1 by the application: NOT seen)"; fail=1; }
  fi
}
expect_bp() {  # label ups dns: the TLP Bypass shell lines: <ups> Upstream ports with Configuration requests forwarded to the application, <dns> Downstream ports
  local log=$S/$1.run.log
  [ "$(grep -ac '^PTILE: TLP Bypass Upstream: [1-9][0-9]* Configuration request(s) forwarded to the application' "$log")" = "$2" ] && [ "$(grep -ac '^PTILE: TLP Bypass Downstream: ' "$log")" = "$3" ] || { echo "    (expected $2 Upstream and $3 Downstream TLP Bypass port(s): NOT seen)"; fail=1; }
}
expect_filter() {  # label up|dn strip(0|1) ports: the receive filter of TLP Bypass (Appendix D, serr_out_o, Strip ECRC) saw every probe and did what the guide says (tools/bypass/check_summary.py)
  python3 -I "$HERE/tools/bypass/check_summary.py" "$S/$1.run.log" PTILE "$2" "$3" "$4" || fail=1
}
expect_fail() {  # label rule-regex [port]
  # single port: the run fails naming the rule and prints no PASS verdict. With a port (a bifurcated IP): the other ports may well have printed their PASS verdicts before the
  # late failure of this one, so the expectation is per port: exactly one FAIL line, naming the rule and the instance of port <port>, and no PASS verdict of that port.
  local log=$S/$1.run.log p=${3:-}
  if [ -z "$p" ]; then
    if [ "$rc" -ne 0 ] && grep -q "^PCIE4: FAIL.*$2" "$log" && ! grep -q '^PCIE4: PASS' "$log"; then echo "    (expected failure naming '$2': seen)"
    else echo "    (expected a failure naming '$2': NOT seen)"; fail=1; fi
  else
    if [ "$rc" -ne 0 ] && [ "$(grep -c '^PCIE4: FAIL' "$log")" = 1 ] && grep -q "^PCIE4: FAIL.*$2.*instance tb.dut.core_p$p)" "$log" && ! grep -q "^PCIE4: PASS (port $p:" "$log"; then
      echo "    (expected failure naming '$2' in port $p only: seen; $(grep -c '^PCIE4: PASS' "$log") other port(s) had already passed)"
    else echo "    (expected a failure naming '$2' in port $p only: NOT seen)"; fail=1; fi
  fi
}
for m in $MODES; do
  cfg=$HERE/tools/ptile/samples/ptile_$m.json
  build "$m" "$cfg" || continue
  for path in composed fast; do
    for prog in pio_smoke dma_e2e msix_pba; do
      for lat in 27 0; do
        l="$m-$prog-$path-lat$lat"
        run "$l" "$m" "$prog" +PCIE4_PATH=$path +PTILE_RX_LAT=$lat; expect_pass "$l"
      done
    done
    # interrupts and resets as a driver drives them (crates/ptile-carc/src/programs.rs)
    for prog in ptile_intx ptile_flr ptile_msix_vec ptile_msi_off; do
      l="$m-$prog-$path"
      run "$l" "$m" "$prog" +PCIE4_PATH=$path; expect_pass "$l"
    done
    # 10-bit tags (T8, then T9) and a TLP prefix on the write-back (the shell restores T9/T8 on the completions and drops the prefix)
    l="$m-ptile_tag10-$path-t8"; run "$l" "$m" ptile_tag10 +PCIE4_PATH=$path +PTILE_WIDE_TAGS=1; expect_pass "$l"
    l="$m-ptile_tag10-$path-t9-prefix"; run "$l" "$m" ptile_tag10 +PCIE4_PATH=$path +PTILE_WIDE_TAGS=2 +PTILE_PREFIX=1; expect_pass "$l"
    l="$m-dma_e2e-$path-stall"
    run "$l" "$m" dma_e2e +PCIE4_PATH=$path +PTILE_TX_STALL=7,3; expect_pass "$l"
  done
done
# multi-vector MSI (Multiple Message Capable 4): its own configuration
if [[ " $MODES " == *" x8 "* ]]; then
  build mv "$HERE/tools/ptile/samples/ptile_x8_mv.json" && for path in composed fast; do
    l="mv-ptile_msi-$path"; run "$l" mv ptile_msi +PCIE4_PATH=$path; expect_pass "$l"
  done
fi
# SR-IOV (rtl/ptile_ref_sr): PFs and VFs, each with its own BAR0 and register window; the VF FLR program
if [[ " $MODES " == *" x8 "* ]]; then
  build sr8 "$HERE/tools/ptile/samples/ptile_x8_sriov.json" && for path in composed fast; do
    for prog in ptile_sriov ptile_vf_flr; do
      l="sr8-$prog-$path"; run "$l" sr8 "$prog" +PCIE4_PATH=$path; expect_pass "$l"
    done
    l="sr8-ptile_sriov-$path-stall"; run "$l" sr8 ptile_sriov +PCIE4_PATH=$path +PTILE_TX_STALL=7,3 +PTILE_RX_LAT=0; expect_pass "$l"
  done
  # the function-aware application on a single-function configuration: the same programs, the same results as rtl/ptile_ref
  build srref "$HERE/tools/ptile/samples/ptile_x8.json" "--app sr" && for path in composed fast; do
    for prog in pio_smoke dma_e2e msix_pba ptile_flr ptile_intx ptile_msix_vec; do
      l="srref-$prog-$path"; run "$l" srref "$prog" +PCIE4_PATH=$path; expect_pass "$l"
    done
  done
fi
if [[ " $MODES " == *" x16 "* ]]; then
  build sr16 "$HERE/tools/ptile/samples/ptile_x16_sriov.json" && for path in composed fast; do
    l="sr16-ptile_sriov-$path"; run "$l" sr16 ptile_sriov +PCIE4_PATH=$path; expect_pass "$l"
  done
fi
# x16 as a Root Port (Configuration Mode 0 is EP/RP/BP, guide Tbl 10): the two-segment root port application (rtl/ptile_rp_ref_x16 around rtl/ptile_rp_ref), the TX credits finite, then with the
# hot plug interface (sys_*), int_status_o (hot plug events, AER root errors, the device's INTx) and the byte parity ports
if [[ " $MODES " == *" x16 "* ]]; then
  build xrp16 "$HERE/tools/ptile/samples/ptile_x16_rp.json" && for path in composed fast; do
    l="xrp16-$path"; run "$l" xrp16 rp +PCIE4_PATH=$path; expect_pass "$l"
    l="xrp16-$path-stall"; run "$l" xrp16 rp +PCIE4_PATH=$path +PTILE_RX_LAT=0 +PTILE_TX_STALL=7,3; expect_pass "$l"
    # a link partner with a tiny receive buffer: the credit limit is reached and the application waits for the credits to come back
    l="xrp16-$path-small-credits"; run "$l" xrp16 rp +PCIE4_PATH=$path +PTILE_PARTNER_CREDITS=small; expect_pass "$l"
  done
  build xrphp16 "$HERE/tools/ptile/samples/ptile_x16_rp_hp.json" && for path in composed fast; do
    l="xrphp16-$path"; run "$l" xrphp16 rp +PCIE4_PATH=$path; expect_pass "$l"; expect_rp_hp "$l" 1 1
    l="xrphp16-$path-stall"; run "$l" xrphp16 rp +PCIE4_PATH=$path +PTILE_RX_LAT=0 +PTILE_TX_STALL=7,3; expect_pass "$l"; expect_rp_hp "$l" 1 1
  done
fi
# TLP Bypass (guide 3.3, Tbl 41): the user's logic is the Transaction Layer. Upstream ports (rtl/ptile_up_ref: Configuration TLPs forwarded to the application and completed by it, BAR0 PIO,
# DMA, interrupt, the Lite configuration space through the User Avalon-MM interface) face a root complex model, Downstream ports (rtl/ptile_rp_ref BP = 1) the device model of the Root
# Port runs; x16 UP and DN, x8x8 UP/UP, UP/DN, DN/DN and the Endpoint next to an Upstream port (EP*/UP, UP/EP*), x4x4x4x4 all UP and all DN
if [[ " $MODES " == *" x16 "* ]]; then
  build bpx16u "$HERE/tools/ptile/samples/ptile_x16_bp_up.json" && for path in composed fast; do
    l="bpx16u-$path"; run "$l" bpx16u up +PCIE4_PATH=$path; expect_pass "$l"; expect_bp "$l" 1 0; expect_filter "$l" up 0 1
    l="bpx16u-$path-stall"; run "$l" bpx16u up +PCIE4_PATH=$path +PTILE_RX_LAT=0 +PTILE_TX_STALL=7,3; expect_pass "$l"; expect_bp "$l" 1 0; expect_filter "$l" up 0 1
  done
  # Strip ECRC on ("Strip ECRC: Strip off the ECRC field from the TLP payload when the TD bit is set", only in TLP Bypass mode): the digests are removed and checked, ECRC errors are reported
  build bpx16us "$HERE/tools/ptile/samples/ptile_x16_bp_up_strip.json" && for path in composed fast; do
    l="bpx16us-$path"; run "$l" bpx16us up +PCIE4_PATH=$path; expect_pass "$l"; expect_bp "$l" 1 0; expect_filter "$l" up 1 1
  done
  build bpx16d "$HERE/tools/ptile/samples/ptile_x16_bp_dn.json" && for path in composed fast; do
    l="bpx16d-$path"; run "$l" bpx16d rp +PCIE4_PATH=$path; expect_pass "$l"; expect_bp "$l" 0 1; expect_filter "$l" dn 0 1
    l="bpx16d-$path-small-credits"; run "$l" bpx16d rp +PCIE4_PATH=$path +PTILE_PARTNER_CREDITS=small; expect_pass "$l"; expect_filter "$l" dn 0 1
  done
  build bpx16ds "$HERE/tools/ptile/samples/ptile_x16_bp_dn_strip.json" && for path in composed fast; do
    l="bpx16ds-$path"; run "$l" bpx16ds rp +PCIE4_PATH=$path; expect_pass "$l"; expect_bp "$l" 0 1; expect_filter "$l" dn 1 1
  done
fi
if [[ " $MODES " == *" x8 "* ]]; then
  build bp2x8ud "$HERE/tools/ptile/samples/ptile_2x8_bp_ud.json" && for path in composed fast; do
    l="bp2x8ud-$path"; run "$l" bp2x8ud rp +PCIE4_PATH=$path; expect_pass_n "$l" 2; expect_bp "$l" 1 1; expect_filter "$l" up 0 1; expect_filter "$l" dn 0 1
    l="bp2x8ud-$path-stall"; run "$l" bp2x8ud rp +PCIE4_PATH=$path +PTILE_RX_LAT=0 +PTILE_TX_STALL=5,2; expect_pass_n "$l" 2; expect_bp "$l" 1 1; expect_filter "$l" up 0 1; expect_filter "$l" dn 0 1
  done
  build bp2x8uds "$HERE/tools/ptile/samples/ptile_2x8_bp_ud_strip.json" && for path in composed fast; do
    l="bp2x8uds-$path"; run "$l" bp2x8uds rp +PCIE4_PATH=$path; expect_pass_n "$l" 2; expect_bp "$l" 1 1; expect_filter "$l" up 1 1; expect_filter "$l" dn 1 1
  done
  # the x8x8 entries of Tbl 41 with an Endpoint: EP*/UP and UP/EP* ("(*) TLP Bypass is not enabled in Endpoint mode", Tbl 85 "TLP Bypass Off : Endpoint"): an ordinary Endpoint port (rtl/ptile_ref_sr,
  # a host program of its own) beside an Upstream Bypass port (rtl/ptile_up_ref, the root complex model); both ports pass, each with its own checker
  build bp2x8eu "$HERE/tools/ptile/samples/ptile_2x8_ep_up.json" && for path in composed fast; do
    l="bp2x8eu-$path"; run "$l" bp2x8eu dma_e2e +PCIE4_PATH=$path; expect_pass_n "$l" 2; expect_bp "$l" 1 0; expect_filter "$l" up 0 1
    l="bp2x8eu-$path-stall"; run "$l" bp2x8eu pio_smoke +PCIE4_PATH=$path +PTILE_RX_LAT=0 +PTILE_TX_STALL=5,2; expect_pass_n "$l" 2; expect_bp "$l" 1 0; expect_filter "$l" up 0 1
  done
  build bp2x8ue "$HERE/tools/ptile/samples/ptile_2x8_up_ep.json" && for path in composed fast; do
    l="bp2x8ue-$path"; run "$l" bp2x8ue msix_pba +PCIE4_PATH=$path; expect_pass_n "$l" 2; expect_bp "$l" 1 0; expect_filter "$l" up 0 1
    l="bp2x8ue-$path-stall"; run "$l" bp2x8ue dma_e2e +PCIE4_PATH=$path +PTILE_RX_LAT=0 +PTILE_TX_STALL=5,2; expect_pass_n "$l" 2; expect_bp "$l" 1 0; expect_filter "$l" up 0 1
  done
  build bp4x4up "$HERE/tools/ptile/samples/ptile_4x4_bp_up.json" && for path in composed fast; do
    l="bp4x4up-$path"; run "$l" bp4x4up up +PCIE4_PATH=$path; expect_pass_n "$l" 4; expect_bp "$l" 4 0; expect_filter "$l" up 0 4
  done
  build bp4x4ups "$HERE/tools/ptile/samples/ptile_4x4_bp_up_strip.json" && { l="bp4x4ups-composed"; run "$l" bp4x4ups up +PCIE4_PATH=composed; expect_pass_n "$l" 4; expect_bp "$l" 4 0; expect_filter "$l" up 1 4; }
  build bp4x4dn "$HERE/tools/ptile/samples/ptile_4x4_bp_dn.json" && for path in composed fast; do
    l="bp4x4dn-$path"; run "$l" bp4x4dn rp +PCIE4_PATH=$path; expect_pass_n "$l" 4; expect_bp "$l" 0 4; expect_filter "$l" dn 0 4
    l="bp4x4dn-$path-stall"; run "$l" bp4x4dn rp +PCIE4_PATH=$path +PTILE_RX_LAT=0 +PTILE_TX_STALL=5,2; expect_pass_n "$l" 4; expect_bp "$l" 0 4; expect_filter "$l" dn 0 4
  done
  build bp4x4dns "$HERE/tools/ptile/samples/ptile_4x4_bp_dn_strip.json" && { l="bp4x4dns-composed"; run "$l" bp4x4dns rp +PCIE4_PATH=composed; expect_pass_n "$l" 4; expect_bp "$l" 0 4; expect_filter "$l" dn 1 4; }
fi
# configuration intercept interface (rtl/ptile_ref_sr with CII = 1): bus master followed through the CII, VSEC window, overrides, halt
if [[ " $MODES " == *" x8 "* ]]; then
  build cii8 "$HERE/tools/ptile/samples/ptile_x8_cii.json" && for path in composed fast; do
    l="cii8-ptile_cii-$path"; run "$l" cii8 ptile_cii +PCIE4_PATH=$path; expect_pass "$l"
    l="cii8-ptile_sriov-$path"; run "$l" cii8 ptile_sriov +PCIE4_PATH=$path +PTILE_TX_STALL=7,3; expect_pass "$l"
  done
fi
# bifurcation: 2x8 (endpoints) and 4x4 (Root Ports), a host program per port of the 2x8 (+PORT<n>_PCIE4_HOST), traffic on every port, TX jitter and RX readyLatency at both extremes
if [[ " $MODES " == *" x8 "* ]]; then
  build mp2x8 "$HERE/tools/ptile/samples/ptile_2x8.json" && for path in composed fast; do
    l="mp2x8-$path"; run "$l" mp2x8 pio_smoke +PORT1_PCIE4_HOST=dma_e2e +PCIE4_PATH=$path; expect_pass_n "$l" 2
    l="mp2x8-$path-flr-msix"; run "$l" mp2x8 ptile_flr +PORT1_PCIE4_HOST=msix_pba +PCIE4_PATH=$path +PTILE_RX_LAT=0 +PTILE_TX_STALL=7,3; expect_pass_n "$l" 2
  done
  # 4x4 = four ROOT PORTS (guide Tbl 10, Configuration Mode 2): the root port application of rtl/ptile_rp_ref on every port, the model is the device behind it
  # (no host program: the application ends the run with the device's TEST_DONE register, the verdict is the device's)
  build mp4x4 "$HERE/tools/ptile/samples/ptile_4x4.json" && for path in composed fast; do
    l="mp4x4-$path"; run "$l" mp4x4 rp +PCIE4_PATH=$path; expect_pass_n "$l" 4
    l="mp4x4-$path-stall"; run "$l" mp4x4 rp +PCIE4_PATH=$path +PTILE_RX_LAT=0 +PTILE_TX_STALL=5,2; expect_pass_n "$l" 4
  done
  # the same with hot plug (sys_*), int_status_o and the byte parity ports on every port
  build mp4x4hp "$HERE/tools/ptile/samples/ptile_4x4_hp.json" && for path in composed fast; do
    l="mp4x4hp-$path"; run "$l" mp4x4hp rp +PCIE4_PATH=$path; expect_pass_n "$l" 4; expect_rp_hp "$l" 4 0
  done
fi
if [ "${FAULTS:-1}" != 0 ] && [[ " $MODES " == *" x8 "* ]]; then
  cfg=$HERE/tools/ptile/samples/ptile_x8.json
  # TL7: X on the application's tx_st_valid_i
  build xvalid "$cfg" "--x-tx-valid-ns 8000" && { run xvalid xvalid dma_e2e; expect_fail xvalid 'PTILE-CHK PT-FR-12'; }
  # FLR guard: an application that never answers the FLR
  build noflr "$cfg" "--no-flr-done" && { run noflr noflr flr_only +PCIE4_FLR_TIMEOUT=5000; expect_fail noflr 'within 5000'; }
  # protocol faults of the application: each ends with its own rule ID (the reference application's +PTILE_FAULT=<n>, tools/ptile/faults.py; the x8 binary)
  for f in $(python3 -I "$HERE/tools/ptile/faults.py" --list); do
    tag=fault-$f
    ftag=$(python3 -I "$HERE/tools/ptile/faults.py" --tag "$f")
    # a fault of port <n> of a bifurcated IP ends in the checker of THAT port (per-port expectation: the other ports' PASS verdicts are no defence)
    case "$ftag" in mp*|bp2x8*|bp4x4*) pe=$(python3 -I "$HERE/tools/ptile/faults.py" --port "$f") ;; *) pe= ;; esac
    { run "$tag" "$ftag" "$(python3 -I "$HERE/tools/ptile/faults.py" --host "$f")" $(python3 -I "$HERE/tools/ptile/faults.py" --args "$f"); expect_fail "$tag" "PTILE-CHK $(python3 -I "$HERE/tools/ptile/faults.py" --rule "$f")" "$pe"; }
  done
fi
exit $fail
