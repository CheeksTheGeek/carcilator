// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// The sideband half of a DDR5 module testbench: the module's I2C / I3C bus (SPD5118 hub, PMIC, TS5111 as sb_dev, the host as sb_host playing
// the scenario +SB_SCEN=MOD:clean) with the pin monitor (sb_mon). `done` rises when the host has read the SPD image through the hub, enabled
// the PMIC and seen PWR_GOOD, read the temperature and judged them (the scenario's judge prints the `MOD VIOLATION` lines). Same bus
// resolution as tb_sb.sv; the fine wake clock is 10 ns here (1 ns in tb_sb.sv).
`timescale 1ps/1ps

module mod_sideband (
  output wire done,
  output wire [7:0] pmic_pins
);
  logic wake = 1'b0;
  wire fast;
  // +NOSB: debug shortcut, the sideband phase is skipped (done at once, the bus idle)
  logic skip = 1'b0;
  initial skip = $test$plusargs("NOSB");
  wire done_h;
  assign done = skip ? 1'b1 : done_h;
  initial begin
    #1;
    if (!skip) forever begin
      #(fast ? 5000 : 500000) wake = ~wake;   // 10 ns ticks while the controller is busy, 1 us otherwise (the module runs have no ns-exact limits)
    end
  end

  wire h_scl, h_oe, h_o, hub_oe, hub_o, pm_oe, pm_o, ts_oe, ts_o;
  wire [15:0] stim;
  wire [7:0] hub_pins, ts_pins;
  wire [31:0] hviol, mviol;
  wire any_lo = (h_oe & ~h_o) | (hub_oe & ~hub_o) | (pm_oe & ~pm_o) | (ts_oe & ~ts_o);
  wire sda = ~any_lo;
  wire scl = h_scl;
  wire d_hi = (hub_oe & hub_o) | (pm_oe & pm_o) | (ts_oe & ts_o);
  wire d_lo = (hub_oe & ~hub_o) | (pm_oe & ~pm_o) | (ts_oe & ~ts_o);
  wire d_oe = d_hi | d_lo;
  wire d_o = d_hi;

  sb_dev #(.KIND(0), .HID(0)) hub (.wake(wake), .scl(scl), .sda(sda), .stim(stim), .sda_oe(hub_oe), .sda_o(hub_o), .pins(hub_pins));
  sb_dev #(.KIND(1)) pmic (.wake(wake), .scl(scl), .sda(sda), .stim(stim), .sda_oe(pm_oe), .sda_o(pm_o), .pins(pmic_pins));
  sb_dev #(.KIND(2)) ts (.wake(wake), .scl(scl), .sda(sda), .stim(stim), .sda_oe(ts_oe), .sda_o(ts_o), .pins(ts_pins));
  sb_host #(.Q_PS(10000)) host (.wake(wake), .scl(scl), .sda(sda), .ext(pmic_pins), .scl_o(h_scl), .sda_oe(h_oe), .sda_o(h_o), .stim(stim), .fast(fast), .done(done_h), .viol(hviol));
  sb_mon sbmon (.wake(wake), .scl(scl), .sda(sda), .h_oe(h_oe), .h_o(h_o), .d_oe(d_oe), .d_o(d_o), .viol(mviol));
endmodule
