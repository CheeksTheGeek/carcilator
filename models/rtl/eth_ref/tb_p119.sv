// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH 200GBASE-R / 400GBASE-R / 800GBASE-R PCS lane testbench (IEEE 802.3-2022 Clause 119, 802.3df Clause 172): the SystemVerilog reference transmitter eth_p119_tx.sv (written from the
// clauses; 66-bit block stream, 257-bit transcoding, scrambling, marker groups, RS(544,514), interleaving, lane distribution) drives the PCS lanes; the foreign monitor eth_p119_mon (crates/eth-carc)
// judges them (Pcs119Checker N1..N5 per flow, Pcs800Checker N6 / N7) and compares every symbol with the golden Rust transmitter fed with the same stream, and ends the run after PAIRS pairs.
//
//   CFG 0 200GBASE-R, 1 400GBASE-R, 2 800GBASE-R flow 0 alone, 3 flow 1 alone, 4 both flows of 800GBASE-R; PERIOD pairs of codewords between marker groups (the standard: 2048 / 4096;
//   2047 / 2049 -> ETH-N2)
//   +SF=n  tx_am_sf (bit 0 = tx_am_sf<0>)   +XS=1  the client is a PHY XS (the monitor)
//   +FAULT=n  170 ETH-N1   172 ETH-N3   173 ETH-N4   174 ETH-N5   175 ETH-N6 (CFG 4)   176 ETH-N7 (CFG 4)
`timescale 1ps/1ps

module tb;
  parameter int CFG = 1;
  parameter longint PAIRS = 100;
  parameter longint PERIOD = 4096;
  parameter longint WATCH_US = 40000000;

  logic clk = 1'b0;
  always #3200 clk = ~clk;
  logic rst_n = 1'b0;
  initial #20000 rst_n = 1'b1;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire [319:0] sym;
  wire start, sdone;
  eth_p119_tx #(.NF(CFG == 4 ? 2 : 1), .LANES(CFG == 0 ? 8 : 16), .TBL(CFG == 4 ? 2 : CFG), .AMB(CFG == 0 ? 4 : 8), .PAD(CFG == 0 ? 65 : 133), .PERIOD(PERIOD), .PAIRS(PAIRS))
    src (.clk(clk), .rst_n(rst_n), .fault(fault), .sym(sym), .start(start), .done(sdone));

  wire [31:0] viol;
  wire done;
  eth_p119_mon #(.CFG(CFG), .PAIRS(PAIRS), .PERIOD(PERIOD)) mon (.clk(clk), .sym(sym), .start(start), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
