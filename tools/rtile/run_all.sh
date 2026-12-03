#!/bin/bash
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Run the R-tile shell with rtl/rtile_ref under Carcilator: pio_smoke, dma_e2e and msix_pba, the interrupt / reset / tag programs of
# crates/ptile-carc/src/programs.rs (ptile_intx, ptile_flr, ptile_msix_vec, ptile_msi_off, ptile_msi, ptile_tag10), the Avalon-ST checker
# on (+RTILE_CHECK), TX ready jitter, all three segment modes, the composed and the fast path; then the fault runs, each of which must end
# with `RTILE-CHK <rule>`. Prints each run's result lines and exits non-zero if any run did not PASS (or a fault run did not fail with its rule).
# Then SR-IOV (rtl/rtile_ref_sr: PFs and VFs, the VF FLR), the configuration intercept interface, and the bifurcated modes 2x8 / 4x4 (a host program per port,
# traffic on every port), each with fault runs ending in the rule of the checker of the port that has the fault.
# Usage: tools/rtile/run_all.sh <scratch dir> [x8] [x16] [x16w] [bif]      (default: x8 x16 x16w bif; `bif` = SR-IOV, CII and the bifurcated modes)
# Env: CPUS (default 3), RTILE_BUILD_TARGET (Carcilator target dir prefix), FAULTS=0 skips the fault runs.
set -u
HERE=$(cd "$(dirname "$0")/../.." && pwd)
S=$1; shift
mkdir -p "$S"
MODES=${*:-x8 x16 x16w bif}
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
  grep -aE '^(PCIE4: (PASS|FAIL)|RTILE-CHK|RTILE: (bridge|double-width))|X/Z|enumerated' "$log" | head -8 | sed 's/^/    /'
  return 0
}
expect_pass() {
  local log=$S/$1.run.log
  grep -aq '^PCIE4: PASS' "$log" && grep -aq '^RTILE-CHK: PASS' "$log" && [ "$rc" -eq 0 ] || fail=1
}
expect_fail() {  # label rule-regex [port]
  # single port: the run fails naming the rule and prints no PASS verdict. With a port (a bifurcated IP): the other ports may well have printed their PASS verdicts before the
  # late failure of this one, so the expectation is per port: exactly one FAIL line, naming the rule and the instance of port <port>, and no PASS verdict of that port.
  local log=$S/$1.run.log p=${3:-}
  if [ -z "$p" ]; then
    if [ "$rc" -ne 0 ] && grep -aq "^PCIE4: FAIL.*$2" "$log" && ! grep -aq '^PCIE4: PASS' "$log"; then echo "    (expected failure naming '$2': seen)"
    else echo "    (expected a failure naming '$2': NOT seen)"; fail=1; fi
  else
    if [ "$rc" -ne 0 ] && [ "$(grep -ac '^PCIE4: FAIL' "$log")" = 1 ] && grep -aq "^PCIE4: FAIL.*$2.*instance tb.dut.core_p$p)" "$log" && ! grep -aq "^PCIE4: PASS (port $p:" "$log"; then
      echo "    (expected failure naming '$2' in port $p only: seen; $(grep -ac '^PCIE4: PASS' "$log") other port(s) had already passed)"
    else echo "    (expected a failure naming '$2' in port $p only: NOT seen)"; fail=1; fi
  fi
}
expect_vf_probe() {  # label: VF configuration read through hip_reconfig: the two VFs the program enabled read Vendor ID and Device ID FFFFh (PCIe Base 9.3.4.1.1 / 9.3.4.1.2), the one it never enabled and the one beyond TotalVFs read 0 (no probe line)
  local log=$S/$1.run.log
  if grep -aq 'probe (port 0, pf 0, vf 0, vf_active): configuration DW0 ffffffff' "$log" && grep -aq 'probe (port 0, pf 0, vf 1, vf_active): configuration DW0 ffffffff' "$log" \
     && ! grep -aqE 'probe \(port 0, pf 0, vf (3|4),' "$log"; then echo "    (VF configuration through hip_reconfig: VF 0 and 1 read ffffffff, VF 3 (not enabled) and VF 4 (beyond TotalVFs) read 0)"
  else echo "    (VF configuration reads through hip_reconfig: NOT as expected)"; fail=1; fi
}
expect_pass_n() {  # label ports: every port ends with PCIE4: PASS and RTILE-CHK: PASS
  local log=$S/$1.run.log
  [ "$(grep -ac '^PCIE4: PASS' "$log")" = "$2" ] && [ "$(grep -ac '^RTILE-CHK: PASS' "$log")" = "$2" ] && [ "$rc" -eq 0 ] || { echo "    (expected $2 PASS lines of each kind)"; fail=1; }
}
expect_vf_scale() {  # label: the VF probe through hip_reconfig on the 8 PF / 240 VF configuration: PF 0 has 120 VFs, all enabled: VF 0, 1 and 119 read ffffffff, VF 120 (beyond TotalVFs) no line
  local log=$S/$1.run.log
  if grep -aq 'probe (port 0, pf 0, vf 119, vf_active): configuration DW0 ffffffff' "$log" && ! grep -aqE 'probe \(port 0, pf 0, vf 120,' "$log"; then echo "    (VF configuration through hip_reconfig: VF 119 reads ffffffff, VF 120 (beyond TotalVFs) reads 0)"
  else echo "    (VF configuration reads through hip_reconfig at scale: NOT as expected)"; fail=1; fi
}
expect_vf_max() {  # label: the 2048-VF device (8 PFs, function offsets up to 2055): every VF touched, 1800 of them on further bus numbers, the VF configuration probes through hip_reconfig
  local log=$S/$1.run.log
  if grep -aq 'PCIE4: ptile_sriov_max: 8 PFs, 2048 VFs (function offsets up to 2055, 1800 VFs on further bus numbers): every VF touched' "$log" \
     && grep -aq 'probe (port 0, pf 0, vf 999, vf_active): configuration DW0 ffffffff' "$log" && ! grep -aqE 'probe \(port 0, pf 0, vf 1000,' "$log"; then echo "    (2048 VFs: all touched, 1800 on further bus numbers, VF 999 reads ffffffff, VF 1000 beyond TotalVFs reads 0)"
  else echo "    (the 2048-VF run: NOT as expected)"; fail=1; fi
}
expect_rp_irq() {  # label: the Root Port received the device's three error messages (AER steps) and the hot plug interface was on
  local log=$S/$1.run.log
  grep -aq 'RTILE: Root Port: error messages received ERR_COR 1 ERR_NONFATAL 3 ERR_FATAL 1, hot plug interface on' "$log" || { echo "    (expected the error messages ERR_COR / NONFATAL / FATAL and the hot plug interface: NOT seen)"; fail=1; }
}
expect_rp_events() {  # label hp [ports]: the Root Port's own events: PME_Turn_Off acknowledged, one hot reset, the Slot Control commands (6 with the hot plug interface), the errors it detected (2 uncorrectable, 1 correctable)
  local log=$S/$1.run.log n=${3:-1} cmds=0 ctl=0x0000
  [ "$2" = 1 ] && { cmds=6; ctl=0x001f; }
  [ "$(grep -ac "RTILE: Root Port events: PME_Turn_Off sent 1 acknowledged 1, hot resets 1, hot plug commands $cmds (Slot Control $ctl), uncorrectable errors logged 2, correctable 1" "$log")" = "$n" ] || { echo "    (expected the Root Port's PME_Turn_Off / hot reset / Slot Control / error events on $n port(s): NOT seen)"; fail=1; }
}
expect_rp_irq_n() {  # label ports: every port's Root Port received the device's error messages and had the hot plug interface on
  local log=$S/$1.run.log
  [ "$(grep -ac 'RTILE: Root Port: error messages received ERR_COR 1 ERR_NONFATAL 3 ERR_FATAL 1, hot plug interface on' "$log")" = "$2" ] || { echo "    (expected the error messages and the hot plug interface on $2 port(s): NOT seen)"; fail=1; }
}
expect_bp() {  # label ups dns: the TL Bypass shell lines: <ups> Upstream ports with Configuration requests forwarded to the application, <dns> Downstream ports
  local log=$S/$1.run.log
  [ "$(grep -ac '^RTILE: TL Bypass Upstream: [1-9][0-9]* Configuration request(s) forwarded to the application' "$log")" = "$2" ] && [ "$(grep -ac '^RTILE: TL Bypass Downstream: ' "$log")" = "$3" ] || { echo "    (expected $2 Upstream and $3 Downstream TL Bypass port(s): NOT seen)"; fail=1; }
}
expect_filter() {  # label up|dn strip(0|1) ports: the receive filter of TL Bypass (Appendix D, serr_out_o, Strip ECRC) saw every probe and did what the guide says (tools/bypass/check_summary.py)
  python3 -I "$HERE/tools/bypass/check_summary.py" "$S/$1.run.log" RTILE "$2" "$3" "$4" || fail=1
}
expect_ptm() {  # label n: n ports ran the testbench's PTM test (three manual updates, one clk_updated_o pulse each, the local clock advancing)
  local log=$S/$1.run.log
  [ "$(grep -aEc '^RTILE: PTM port [0-9]+: 3 manual update' "$log")" = "$2" ] && [ "$(grep -aEc '^RTILE: PTM: enabled true, [0-9]+ dialogue.*largest error of the master time ([0-9]|[1-4][0-9]|50) ns' "$log")" = "$2" ] || { echo "    (expected the PTM test on $2 port(s): NOT seen)"; fail=1; }
}
expect_st1() {  # label ports: every port of a double-width bifurcated IP started TLPs in segment 1 (Tbl 60: the combinations the application is allowed to use)
  local log=$S/$1.run.log
  [ "$(grep -aEc '^RTILE: double-width bifurcated port [0-9]+: [1-9][0-9]* TLP' "$log")" = "$2" ] || { echo "    (expected $2 port(s) with TLPs started in segment 1: NOT seen)"; fail=1; }
}
for m in $MODES; do
  [ "$m" = bif ] && continue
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
if [[ " $MODES " == *" bif "* ]]; then
  # SR-IOV (rtl/rtile_ref_sr): PFs and VFs, each with its own BAR0 and register window; the VF FLR program
  build sr8 "$HERE/tools/rtile/samples/rtile_x8_sriov.json" && for path in composed fast; do
    for prog in ptile_sriov ptile_vf_flr; do
      l="sr8-$prog-$path"; run "$l" sr8 "$prog" +PCIE4_PATH=$path; expect_pass "$l"
      [ "$prog" = ptile_sriov ] && expect_vf_probe "$l"
    done
    l="sr8-ptile_sriov-$path-stall"; run "$l" sr8 ptile_sriov +PCIE4_PATH=$path +RTILE_TX_STALL=7,3; expect_pass "$l"
    # legacy INTx of PF1 (app_int_i[1]): Assert / Deassert with the PF's requester ID, its own Interrupt Disable
    l="sr8-ptile_intx_pf-$path"; run "$l" sr8 ptile_intx_pf +PCIE4_PATH=$path; expect_pass "$l"
  done
  # function counts at scale: 8 PFs, 240 VFs (248 functions, the 8-bit ARI function numbers up to 255): functions at the 64-bit word edges of the FLR bookkeeping,
  # the VF FLR below / above function 64, the PF FLR of PF 7, INTx on PFs 1..7
  build sr8x "$HERE/tools/rtile/samples/rtile_x8_sriov8.json" && for path in composed fast; do
    l="sr8x-ptile_sriov_scale-$path"; run "$l" sr8x ptile_sriov_scale +PCIE4_PATH=$path; expect_pass "$l"; expect_vf_scale "$l"
    l="sr8x-ptile_intx_pf-$path"; run "$l" sr8x ptile_intx_pf +PCIE4_PATH=$path; expect_pass "$l"
  done
  # the guide's maximum: 8 PFs and 2048 VFs (function offsets up to 2055, VFs above function 255 on the next eight bus numbers): every VF enabled and touched, the VFs the sparse
  # application implements (rtl/ptile_ref_sr SPARSE) exercised on both sides of the bus-number boundaries, the VF FLR above function 255
  build sr2k "$HERE/tools/rtile/samples/rtile_x8_sriov2k.json" && for path in composed fast; do
    l="sr2k-ptile_sriov_max-$path"; run "$l" sr2k ptile_sriov_max +PCIE4_PATH=$path; expect_pass "$l"; expect_vf_max "$l"
  done
  # the function-aware application on a single-function configuration: the same programs, the same results as rtl/rtile_ref
  build srref "$HERE/tools/rtile/samples/rtile_x8.json" "--app sr" && for path in composed fast; do
    for prog in pio_smoke dma_e2e msix_pba ptile_flr ptile_intx ptile_msix_vec; do
      l="srref-$prog-$path"; run "$l" srref "$prog" +PCIE4_PATH=$path; expect_pass "$l"
    done
  done
  build sr16 "$HERE/tools/rtile/samples/rtile_x16_sriov.json" && for path in composed fast; do
    l="sr16-ptile_sriov-$path"; run "$l" sr16 ptile_sriov +PCIE4_PATH=$path; expect_pass "$l"
  done
  # configuration intercept interface (rtl/rtile_ref_sr with CII = 1): bus master followed through the CII, VSEC window, overrides, halt
  build cii8 "$HERE/tools/rtile/samples/rtile_x8_cii.json" && for path in composed fast; do
    l="cii8-ptile_cii-$path"; run "$l" cii8 ptile_cii +PCIE4_PATH=$path; expect_pass "$l"
    l="cii8-ptile_sriov-$path"; run "$l" cii8 ptile_sriov +PCIE4_PATH=$path +RTILE_TX_STALL=7,3; expect_pass "$l"
  done
  # bifurcation: 2x8 and 4x4, a host program per port (+PORT<n>_PCIE4_HOST), traffic on every port, TX jitter
  build mp2x8 "$HERE/tools/rtile/samples/rtile_2x8.json" && for path in composed fast; do
    l="mp2x8-$path"; run "$l" mp2x8 pio_smoke +PORT1_PCIE4_HOST=dma_e2e +PCIE4_PATH=$path; expect_pass_n "$l" 2
    l="mp2x8-$path-flr-msix"; run "$l" mp2x8 ptile_flr +PORT1_PCIE4_HOST=msix_pba +PCIE4_PATH=$path +RTILE_TX_STALL=7,3; expect_pass_n "$l" 2
  done
  # double-width bifurcated modes (two segments per port, a TLP may start in segment 1 under Tbl 60): the application uses it, the checker (RT-FR-11) accepts exactly those starts
  build mp2x8w "$HERE/tools/rtile/samples/rtile_2x8w.json" && for path in composed fast; do
    l="mp2x8w-$path"; run "$l" mp2x8w pio_smoke +PORT1_PCIE4_HOST=pio_smoke +PCIE4_PATH=$path; expect_pass_n "$l" 2; expect_st1 "$l" 2
    l="mp2x8w-$path-dma"; run "$l" mp2x8w dma_e2e +PORT1_PCIE4_HOST=dma_e2e +PCIE4_PATH=$path; expect_pass_n "$l" 2
    l="mp2x8w-$path-flr-msix"; run "$l" mp2x8w ptile_flr +PORT1_PCIE4_HOST=msix_pba +PCIE4_PATH=$path +RTILE_TX_STALL=7,3; expect_pass_n "$l" 2
  done
  build mp4x4w "$HERE/tools/rtile/samples/rtile_4x4w.json" && for path in composed fast; do
    l="mp4x4w-$path"; run "$l" mp4x4w dma_e2e +PORT1_PCIE4_HOST=dma_e2e +PORT2_PCIE4_HOST=dma_e2e +PORT3_PCIE4_HOST=dma_e2e +PCIE4_PATH=$path; expect_pass_n "$l" 4; expect_st1 "$l" 4
    l="mp4x4w-$path-stall"; run "$l" mp4x4w dma_e2e +PORT1_PCIE4_HOST=pio_smoke +PORT2_PCIE4_HOST=ptile_flr +PORT3_PCIE4_HOST=ptile_msix_vec +PCIE4_PATH=$path +RTILE_TX_STALL=5,2; expect_pass_n "$l" 4
  done
  build mp4x4 "$HERE/tools/rtile/samples/rtile_4x4.json" && for path in composed fast; do
    l="mp4x4-$path"; run "$l" mp4x4 pio_smoke +PORT1_PCIE4_HOST=dma_e2e +PORT2_PCIE4_HOST=msix_pba +PORT3_PCIE4_HOST=ptile_intx +PCIE4_PATH=$path; expect_pass_n "$l" 4
    l="mp4x4-$path-stall"; run "$l" mp4x4 dma_e2e +PORT1_PCIE4_HOST=pio_smoke +PORT2_PCIE4_HOST=ptile_flr +PORT3_PCIE4_HOST=ptile_msix_vec +PCIE4_PATH=$path +RTILE_TX_STALL=5,2; expect_pass_n "$l" 4
  done
  # Root Port mode (rtl/rtile_rp_ref around rtl/ptile_rp_ref: the user's logic is the root port, the model the device behind it; no host program: the application writes the
  # device's TEST_DONE register and the verdict is the device's): x8 (one segment), x16w (four segments) and four Root Ports (4x4: the requester ID on the link is 00:0<port>.0)
  build rp8 "$HERE/tools/rtile/samples/rtile_x8_rp.json" && for path in composed fast; do
    l="rp8-$path"; run "$l" rp8 rp +PCIE4_PATH=$path; expect_pass "$l"; expect_rp_events "$l" 0
    l="rp8-$path-stall"; run "$l" rp8 rp +PCIE4_PATH=$path +RTILE_TX_STALL=7,3; expect_pass "$l"; expect_rp_events "$l" 0
    # a link partner with a tiny receive buffer: the credit limit is reached and the application waits for the credits to come back
    l="rp8-$path-small-credits"; run "$l" rp8 rp +PCIE4_PATH=$path +RTILE_PARTNER_CREDITS=small; expect_pass "$l"
  done
  build rp16w "$HERE/tools/rtile/samples/rtile_x16w_rp.json" && for path in composed fast; do
    l="rp16w-$path"; run "$l" rp16w rp +PCIE4_PATH=$path; expect_pass "$l"; expect_rp_events "$l" 0
    l="rp16w-$path-stall"; run "$l" rp16w rp +PCIE4_PATH=$path +RTILE_TX_STALL=7,3; expect_pass "$l"
  done
  # Root Port with the hot plug interface (sys_* inputs, Slot Status, irq_status_o) and the AER / legacy interrupt steps (every Root Port build has them)
  build rphp8 "$HERE/tools/rtile/samples/rtile_x8_rp_hp.json" && for path in composed fast; do
    l="rphp8-$path"; run "$l" rphp8 rp +PCIE4_PATH=$path; expect_pass "$l"; expect_rp_irq "$l"; expect_rp_events "$l" 1
    l="rphp8-$path-stall"; run "$l" rphp8 rp +PCIE4_PATH=$path +RTILE_TX_STALL=7,3; expect_pass "$l"
  done
  # PTM (Ports 0 and 1, EP) and the parity ports: the testbench drives the application's TX parity and checks the IP's RX parity, and runs the PTM manual-update test
  build ptm16 "$HERE/tools/rtile/samples/rtile_x16_ptm.json" && for path in composed fast; do
    l="ptm16-$path"; run "$l" ptm16 dma_e2e +PCIE4_PATH=$path; expect_pass "$l"; expect_ptm "$l" 1
  done
  build ptm2x8w "$HERE/tools/rtile/samples/rtile_2x8w_ptm.json" && for path in composed fast; do
    l="ptm2x8w-$path"; run "$l" ptm2x8w pio_smoke +PORT1_PCIE4_HOST=dma_e2e +PCIE4_PATH=$path; expect_pass_n "$l" 2; expect_ptm "$l" 2
  done
  # TL Bypass (guide 3.3, Tbl 42): the user's logic is the Transaction Layer. Upstream ports (rtl/ptile_up_ref: Configuration TLPs forwarded to the application and completed by it, BAR0
  # PIO, DMA, interrupt, the Lite configuration space through hip_reconfig) face a root complex model, Downstream ports (rtl/ptile_rp_ref BP = 1) the device model of the Root Port runs;
  # x16 UP, x16 double-width DN, x8/x8 UP/DN and DN/UP (the only mixed roles, double-width too), x4/x4/x4/x4 all UP and all DN
  build bpup16 "$HERE/tools/rtile/samples/rtile_x16_bp_up.json" && for path in composed fast; do
    l="bpup16-$path"; run "$l" bpup16 up +PCIE4_PATH=$path; expect_pass "$l"; expect_bp "$l" 1 0; expect_filter "$l" up 0 1
    l="bpup16-$path-stall"; run "$l" bpup16 up +PCIE4_PATH=$path +RTILE_TX_STALL=7,3; expect_pass "$l"; expect_bp "$l" 1 0; expect_filter "$l" up 0 1
  done
  # Strip ECRC on (the shell's `strip_ecrc`, "Strip ECRC" of the Configuration, Debug and Extension tab): the digests are removed and checked, ECRC errors are reported
  build bpup16s "$HERE/tools/rtile/samples/rtile_x16_bp_up_strip.json" && for path in composed fast; do
    l="bpup16s-$path"; run "$l" bpup16s up +PCIE4_PATH=$path; expect_pass "$l"; expect_bp "$l" 1 0; expect_filter "$l" up 1 1
  done
  build bpdn16w "$HERE/tools/rtile/samples/rtile_x16w_bp_dn.json" && for path in composed fast; do
    l="bpdn16w-$path"; run "$l" bpdn16w rp +PCIE4_PATH=$path; expect_pass "$l"; expect_bp "$l" 0 1; expect_filter "$l" dn 0 1
    l="bpdn16w-$path-small-credits"; run "$l" bpdn16w rp +PCIE4_PATH=$path +RTILE_PARTNER_CREDITS=small; expect_pass "$l"; expect_filter "$l" dn 0 1
  done
  build bpdn16ws "$HERE/tools/rtile/samples/rtile_x16w_bp_dn_strip.json" && for path in composed fast; do
    l="bpdn16ws-$path"; run "$l" bpdn16ws rp +PCIE4_PATH=$path; expect_pass "$l"; expect_bp "$l" 0 1; expect_filter "$l" dn 1 1
  done
  build bp2x8ud "$HERE/tools/rtile/samples/rtile_2x8_bp_ud.json" && for path in composed fast; do
    l="bp2x8ud-$path"; run "$l" bp2x8ud rp +PCIE4_PATH=$path; expect_pass_n "$l" 2; expect_bp "$l" 1 1; expect_filter "$l" up 0 1; expect_filter "$l" dn 0 1
    l="bp2x8ud-$path-stall"; run "$l" bp2x8ud rp +PCIE4_PATH=$path +RTILE_TX_STALL=5,2; expect_pass_n "$l" 2; expect_bp "$l" 1 1; expect_filter "$l" up 0 1; expect_filter "$l" dn 0 1
  done
  build bp2x8uds "$HERE/tools/rtile/samples/rtile_2x8_bp_ud_strip.json" && for path in composed fast; do
    l="bp2x8uds-$path"; run "$l" bp2x8uds rp +PCIE4_PATH=$path; expect_pass_n "$l" 2; expect_bp "$l" 1 1; expect_filter "$l" up 1 1; expect_filter "$l" dn 1 1
  done
  build bp2x8wdu "$HERE/tools/rtile/samples/rtile_2x8w_bp_du.json" && for path in composed fast; do
    l="bp2x8wdu-$path"; run "$l" bp2x8wdu rp +PCIE4_PATH=$path; expect_pass_n "$l" 2; expect_bp "$l" 1 1; expect_filter "$l" up 0 1; expect_filter "$l" dn 0 1
  done
  build bp4x4up "$HERE/tools/rtile/samples/rtile_4x4_bp_up.json" && for path in composed fast; do
    l="bp4x4up-$path"; run "$l" bp4x4up up +PCIE4_PATH=$path; expect_pass_n "$l" 4; expect_bp "$l" 4 0; expect_filter "$l" up 0 4
    l="bp4x4up-$path-stall"; run "$l" bp4x4up up +PCIE4_PATH=$path +RTILE_TX_STALL=5,2; expect_pass_n "$l" 4; expect_bp "$l" 4 0; expect_filter "$l" up 0 4
  done
  build bp4x4ups "$HERE/tools/rtile/samples/rtile_4x4_bp_up_strip.json" && { l="bp4x4ups-composed"; run "$l" bp4x4ups up +PCIE4_PATH=composed; expect_pass_n "$l" 4; expect_bp "$l" 4 0; expect_filter "$l" up 1 4; }
  build bp4x4dn "$HERE/tools/rtile/samples/rtile_4x4_bp_dn.json" && for path in composed fast; do
    l="bp4x4dn-$path"; run "$l" bp4x4dn rp +PCIE4_PATH=$path; expect_pass_n "$l" 4; expect_bp "$l" 0 4; expect_filter "$l" dn 0 4
    l="bp4x4dn-$path-stall"; run "$l" bp4x4dn rp +PCIE4_PATH=$path +RTILE_TX_STALL=5,2; expect_pass_n "$l" 4; expect_bp "$l" 0 4; expect_filter "$l" dn 0 4
  done
  build bp4x4dns "$HERE/tools/rtile/samples/rtile_4x4_bp_dn_strip.json" && { l="bp4x4dns-composed"; run "$l" bp4x4dns rp +PCIE4_PATH=composed; expect_pass_n "$l" 4; expect_bp "$l" 0 4; expect_filter "$l" dn 1 4; }
  # PTM with several functions: the PTM capability is in PF0 only, at the end of its list (PCIe Base 6.0 7.9.15: "required in exactly one Function of the Upstream Port"), after ARI and
  # SR-IOV; one PTM dialogue per context refresh of the multi-function device (6.21.3.1): 2 PFs with 4 + 2 VFs, and 3 PFs without VFs
  build sr8ptm "$HERE/tools/rtile/samples/rtile_x8_sriov_ptm.json" && for path in composed fast; do
    l="sr8ptm-ptile_sriov-$path"; run "$l" sr8ptm ptile_sriov +PCIE4_PATH=$path; expect_pass "$l"; expect_ptm "$l" 1
  done
  build pf3ptm "$HERE/tools/rtile/samples/rtile_x8_pf3_ptm.json" && for path in composed fast; do
    l="pf3ptm-ptile_intx_pf-$path"; run "$l" pf3ptm ptile_intx_pf +PCIE4_PATH=$path; expect_pass "$l"; expect_ptm "$l" 1
  done
  build par4x4 "$HERE/tools/rtile/samples/rtile_4x4_par.json" && for path in composed fast; do
    l="par4x4-$path"; run "$l" par4x4 pio_smoke +PORT1_PCIE4_HOST=dma_e2e +PORT2_PCIE4_HOST=msix_pba +PORT3_PCIE4_HOST=ptile_intx +PCIE4_PATH=$path; expect_pass_n "$l" 4
  done
  build mprphp4x4 "$HERE/tools/rtile/samples/rtile_4x4_rp_hp.json" && for path in composed fast; do
    l="mprphp4x4-$path"; run "$l" mprphp4x4 rp +PCIE4_PATH=$path; expect_pass_n "$l" 4; expect_rp_irq_n "$l" 4; expect_rp_events "$l" 1 4
  done
  build mprp4x4 "$HERE/tools/rtile/samples/rtile_4x4_rp.json" && for path in composed fast; do
    l="mprp4x4-$path"; run "$l" mprp4x4 rp +PCIE4_PATH=$path; expect_pass_n "$l" 4; expect_rp_events "$l" 0 4
    l="mprp4x4-$path-stall"; run "$l" mprp4x4 rp +PCIE4_PATH=$path +RTILE_TX_STALL=5,2; expect_pass_n "$l" 4
  done
fi
if [ "${FAULTS:-1}" != 0 ] && [[ " $MODES " == *" bif "* ]]; then
  # fault runs of the function-aware / CII / bifurcated applications (binary tags of tools/rtile/faults.py)
  for f in $(python3 -I "$HERE/tools/rtile/faults.py" --list); do
    ftag=$(python3 -I "$HERE/tools/rtile/faults.py" --tag "$f")
    [ "$ftag" = x16w ] && continue
    tag=fault-$f
    rule=$(python3 -I "$HERE/tools/rtile/faults.py" --rule "$f"); fp=$(python3 -I "$HERE/tools/rtile/faults.py" --port "$f")
    # a fault of port <n> of a bifurcated IP ends in the checker of THAT port (per-port expectation: the other ports' PASS verdicts are no defence)
    case "$ftag" in mp*|par4x4|bp2x8*|bp4x4*) pe=$fp ;; *) pe= ;; esac
    { run "$tag" "$ftag" "$(python3 -I "$HERE/tools/rtile/faults.py" --host "$f")" $(python3 -I "$HERE/tools/rtile/faults.py" --args "$f"); expect_fail "$tag" "RTILE-CHK $rule" "$pe"; }
    # the parity faults set exactly their bit of the error status register 0x1319 of their port (bit 5 front-end TX parity, bit 2 RX parity, bit 6 back-end TX parity), the other ports' registers stay 0
    case "$rule" in RT-PA-01|RT-PA-02|RT-PA-03)
      case "$rule" in RT-PA-01) bit=32 ;; RT-PA-02) bit=4 ;; *) bit=64 ;; esac
      want=""; for k in 0 1 2 3; do v=0; [ "$k" = "$fp" ] && v=$bit; want="$want${want:+, }port $k $(printf '0x%02x' $v)"; done
      grep -aq "RTILE: parity error status registers (hip_reconfig 0x1319: bit 2 rx_parity_err, bit 5 / 6 tx_parity_err front / back end): $want\$" "$S/$tag.run.log" && echo "    (status register: $want: seen)" || { echo "    (expected the status registers '$want': NOT seen)"; fail=1; } ;; esac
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
    [ "$(python3 -I "$HERE/tools/rtile/faults.py" --tag "$f")" = x16w ] || continue
    tag=fault-$f
    { run "$tag" x16w "$(python3 -I "$HERE/tools/rtile/faults.py" --host "$f")" $(python3 -I "$HERE/tools/rtile/faults.py" --args "$f"); expect_fail "$tag" "RTILE-CHK $(python3 -I "$HERE/tools/rtile/faults.py" --rule "$f")"; }
  done
fi
exit $fail
