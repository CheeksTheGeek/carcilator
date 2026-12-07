// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Sideband bus testbench (JESD403-1C, I2C and I3C Basic SDR) at pin level: the controller engine (sb_host) plays one scenario of
// ddr5mod::i3c::scen against the SPD5118 hub, the PMIC and two TS5111 (SA low / high; sb_dev x4, all on one SCL / SDA), and the pin monitor (sb_mon)
// judges the wires. The bus is resolved here: SDA is low when any agent pulls low, an agent that drives high push-pull while another
// pulls low is contention (the monitor's I3C-D3). The wake clock runs at 1 ns while the controller is busy and at 1 us otherwise.
// Plusarg: +SB_SCEN=<key>:<neg|clean> (d5mtool rules sb). Output: "MOD E2E DONE" when the scenario ended.
`timescale 1ps/1ps

module tb;
  parameter longint WATCH_US = 400000;

  logic wake = 1'b0;
  wire fast;
  initial begin
    forever begin
      #(fast ? 500 : 500000) wake = ~wake;
    end
  end

  wire h_scl, h_oe, h_o, hub_oe, hub_o, pm_oe, pm_o, ts_oe, ts_o, tsh_oe, tsh_o, done;
  wire [15:0] stim;
  wire [7:0] pmic_pins, hub_pins, ts_pins, tsh_pins;
  wire [31:0] hviol, mviol;
  wire any_lo = (h_oe & ~h_o) | (hub_oe & ~hub_o) | (pm_oe & ~pm_o) | (ts_oe & ~ts_o) | (tsh_oe & ~tsh_o);
  wire sda = ~any_lo;
  wire scl = h_scl;
  wire d_hi = (hub_oe & hub_o) | (pm_oe & pm_o) | (ts_oe & ts_o) | (tsh_oe & tsh_o);
  wire d_lo = (hub_oe & ~hub_o) | (pm_oe & ~pm_o) | (ts_oe & ~ts_o) | (tsh_oe & ~tsh_o);
  wire d_oe = d_hi | d_lo;
  wire d_o = d_hi;

  sb_dev #(.KIND(0), .HID(0)) hub (.wake(wake), .scl(scl), .sda(sda), .stim(stim), .sda_oe(hub_oe), .sda_o(hub_o), .pins(hub_pins));
  sb_dev #(.KIND(1)) pmic (.wake(wake), .scl(scl), .sda(sda), .stim(stim), .sda_oe(pm_oe), .sda_o(pm_o), .pins(pmic_pins));
  sb_dev #(.KIND(2)) ts (.wake(wake), .scl(scl), .sda(sda), .stim(stim), .sda_oe(ts_oe), .sda_o(ts_o), .pins(ts_pins));
  sb_dev #(.KIND(3)) ts_sa_high (.wake(wake), .scl(scl), .sda(sda), .stim(16'd0), .sda_oe(tsh_oe), .sda_o(tsh_o), .pins(tsh_pins));
  // the PMIC's outputs (VOUT_1.8V good, VOUT_1.0V good, management ready, switch regulators, PWR_GOOD) are what the host probes
  sb_host host (.wake(wake), .scl(scl), .sda(sda), .ext(pmic_pins), .scl_o(h_scl), .sda_oe(h_oe), .sda_o(h_o), .stim(stim), .fast(fast), .done(done), .viol(hviol));
  sb_mon mon (.wake(wake), .scl(scl), .sda(sda), .h_oe(h_oe), .h_o(h_o), .d_oe(d_oe), .d_o(d_o), .viol(mviol));

  initial begin
    #(WATCH_US * 1000000);
    $display("MOD E2E FAIL: watchdog (%0d us) done=%b", WATCH_US, done);
    $finish;
  end

  always @(posedge wake) begin
    if (done) begin
      $display("MOD E2E DONE host violations=%0d monitor violations=%0d", hviol, mviol);
      $finish;
    end
  end
endmodule
