// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH MDIO testbench: the SystemVerilog reference station management entity (eth_mdio_sta.sv) <-> the Carcilator PHY model (eth_mdio_phy: Clause 22 registers, Clause 45
// PMA/PMD and PCS devices) with the bus monitor (eth_mdio_mon: frame and timing rules ETH-D1..D8, comparison of the decoded frames with tools/eth/mdio_script.txt; it ends the run).
//
//   +FAULT=n  station defect (eth_mdio_sta.sv): 1 ETH-D1   2 ETH-D2   3 ETH-D3
//   +STA_D_PS=n   delay of the station's MDIO changes after the rising edge of MDC (default 100000 ps; the 10 ns setup and hold of ETH-D4 / D5 allow 10000 .. 390000 ps)
//   +PHY_D_PS=n   delay of the PHY's MDIO changes after the rising edge (default 150000 ps; ETH-D6 allows up to 300000 ps)
//   +MDC_HIGH_PS=n +MDC_LOW_PS=n   MDC high and low time (default 200000 ps each: the 400 ns period, 160 ns minimum high / low of ETH-D7 / D8)
// Output: "ETH E2E PASS [...]" / "ETH E2E FAIL [...]" and "ETH RULES [...] ids" (printed by the monitor), or a watchdog failure.
`timescale 1ps/1ps

module tb;
  parameter longint WATCH_US = 4000;
  parameter int PHYAD = 5;

  integer hi, lo, fv, phy_dly;
  logic [7:0] fault;
  logic mdc = 1'b0;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    hi = 200000;
    lo = 200000;
    phy_dly = 150000;
    if ($value$plusargs("SEED=%d", fv) && fv != 0) begin
      // a seed: MDC high 160 .. 240 ns with the period kept at or above 400 ns, a PHY delay inside 0 .. 300 ns
      hi = 160000 + (fv * 3331) % 80001;
      lo = 400000 - hi + 1000 * (fv % 5);
      phy_dly = 1 + (fv * 104729) % 300000;
    end
    if ($value$plusargs("MDC_HIGH_PS=%d", fv)) hi = fv;
    if ($value$plusargs("MDC_LOW_PS=%d", fv)) lo = fv;
    if ($value$plusargs("PHY_D_PS=%d", fv)) phy_dly = fv;
    #1000000;
    forever begin
      #lo mdc = 1'b1;
      #hi mdc = 1'b0;
    end
  end

  wire sta_oe, sta_o, sta_done;
  wire [31:0] bad;
  logic phy_oe_d = 1'b0, phy_o_d = 1'b0;
  wire phy_oe, phy_o;
  wire bus = sta_oe ? sta_o : (phy_oe_d ? phy_o_d : 1'b1);

  eth_mdio_sta sta (.mdc(mdc), .mdio_i(bus), .fault(fault), .sta_oe(sta_oe), .sta_o(sta_o), .done(sta_done), .bad(bad));
  eth_mdio_phy #(.PHYAD(PHYAD)) phy (.mdc(mdc), .mdio_i(bus), .link(1'b1), .block_lock(1'b1), .hi_ber(1'b0), .ber_cnt(6'd0), .err_blocks(8'd0), .oe(phy_oe), .o(phy_o));

  // the PHY's clock-to-output delay
  always @(phy_oe or phy_o) begin
    #(phy_dly);
    phy_oe_d = phy_oe;
    phy_o_d = phy_o;
  end

  logic stop = 1'b0;
  always @(posedge sta_done) begin
    repeat (3) @(posedge mdc);
    stop = 1'b1;
  end

  wire [31:0] viol;
  wire done;
  eth_mdio_mon mon (.mdc(mdc), .bus(bus), .sta_oe(sta_oe), .phy_oe(phy_oe_d), .stop(stop), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) sta_done=%b viol=%0d", WATCH_US, sta_done, viol);
    $finish;
  end
endmodule
