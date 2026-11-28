#!/bin/bash
# The PIPE fault matrix on the Carcilator build: every fault must be caught by its own rule ID (a `PIPE VIOLATION <rule>` line from the
# checker), never by the testbench's timeout backstop. Also runs the clean build once and the elastic-buffer SKP add/remove runs.
# Usage: tools/pipe/run_faults.sh <build dir of build.sh <dir> 1 in|out>   (5.0 GT/s build: the rate-change faults need it)
set -u
B=$1
VTB="$B/obj/Vtb"
[ -x "$VTB" ] || { echo "no $VTB"; exit 2; }
fail=0
run() { # name, expected rule, args...
  local name=$1 want=$2; shift 2
  local out first
  out=$(cd "$B" && taskset -c "${CPUS:-2-3}" timeout 600 "$VTB" "$@" 2>&1)
  first=$(printf '%s\n' "$out" | grep -o 'PIPE VIOLATION PIPE-[A-Z]*-[0-9]* lane [0-9]* cycle [0-9]*' | head -1)
  all=$(printf '%s\n' "$out" | grep -o 'PIPE VIOLATION PIPE-[A-Z]*-[0-9]*' | awk '{print $3}' | sort -u | tr '\n' ' ')
  if printf '%s\n' "$out" | grep -q 'E2E TIMEOUT'; then
    echo "FAIL  $name: testbench timeout (no rule fired first); rules seen: ${all:-none}"; fail=$((fail + 1))
  elif printf '%s\n' "$all" | grep -qw "$want"; then
    echo "PASS  $name: caught by $want ($first); all rules: $all"
  else
    echo "FAIL  $name: expected $want, got: ${all:-none}"; fail=$((fail + 1))
  fi
}
out=$(cd "$B" && taskset -c "${CPUS:-2-3}" timeout 600 "$VTB" 2>&1)
if printf '%s\n' "$out" | grep -q 'PIPE E2E PASS'; then echo "PASS  clean: $(printf '%s\n' "$out" | grep 'PIPE E2E PASS')"; else echo "FAIL  clean run"; printf '%s\n' "$out" | tail -5; fail=$((fail + 1)); fi
for sk in -1 1; do
  out=$(cd "$B" && taskset -c "${CPUS:-2-3}" timeout 600 "$VTB" +PIPE_SKP_ADJUST=$sk 2>&1)
  if printf '%s\n' "$out" | grep -q 'PIPE E2E PASS'; then echo "PASS  elastic buffer SKP adjust $sk: clean"; else echo "FAIL  elastic buffer SKP adjust $sk"; fail=$((fail + 1)); fi
done
# MAC-side faults (SystemVerilog MAC, +PIPE_MAC_FAULT=<n>)
run mac_reserved_rate PIPE-RATE-02 +PIPE_MAC_FAULT=1
run mac_rate_change_not_idle PIPE-RATE-01 +PIPE_MAC_FAULT=2
run mac_idle_drop_before_status PIPE-RATE-03 +PIPE_MAC_FAULT=3
run mac_rate_change_no_wait PIPE-PWR-02 +PIPE_MAC_FAULT=4
run mac_idle_low_in_p1 PIPE-PWR-03 +PIPE_MAC_FAULT=5
run mac_illegal_power_step PIPE-PWR-01 +PIPE_MAC_FAULT=6
run mac_detect_not_idle PIPE-DET-01 +PIPE_MAC_FAULT=7
run mac_detect_early_drop PIPE-DET-02 +PIPE_MAC_FAULT=8
run mac_bad_cadence PIPE-DV-01 +PIPE_MAC_FAULT=9
run mac_idle_toggle_invalid PIPE-EI-01 +PIPE_MAC_FAULT=10
run mac_bad_reset_values PIPE-RST-01 +PIPE_MAC_FAULT=11
run mac_op_before_phystatus PIPE-RST-02 +PIPE_MAC_FAULT=12
run mac_compliance_in_p1 PIPE-PWR-04 +PIPE_MAC_FAULT=13
run mac_power_while_pending PIPE-PWR-02 +PIPE_MAC_FAULT=14
# PHY-side faults (the PHY model misbehaves; the checker is the only judge)
run phy_phystatus_missing_on_rate_change PIPE-STA-03 +PIPE_PHY_FAULT=no_phystatus_rate
run phy_phystatus_two_cycles PIPE-STA-01 +PIPE_PHY_FAULT=phystatus_two_cycles
run phy_spurious_phystatus PIPE-STA-02 +PIPE_PHY_FAULT=spurious_phystatus
run phy_detect_bad_rxstatus PIPE-DET-03 +PIPE_PHY_FAULT=detect_bad_rxstatus
run phy_rxdv_without_rxvalid PIPE-DV-02 +PIPE_PHY_FAULT=rxdv_without_rxvalid
run phy_rxdv_wrong_rate PIPE-DV-03 +PIPE_PHY_FAULT=rxdv_wrong_rate
run phy_skp_status_two_cycles PIPE-RX-01 +PIPE_PHY_FAULT=skp_status_two_cycles +PIPE_SKP_ADJUST=1
run phy_rxvalid_in_idle PIPE-RX-02 +PIPE_PHY_FAULT=rxvalid_in_idle
run phy_standby_status_stuck PIPE-RX-03 +PIPE_PHY_FAULT=standby_status_stuck
run phy_no_write_ack PIPE-MB-07 +PIPE_PHY_FAULT=no_write_ack
run phy_spurious_write_ack PIPE-MB-08 +PIPE_PHY_FAULT=spurious_write_ack
echo "fault matrix: $fail failure(s)"
exit $((fail > 0))
