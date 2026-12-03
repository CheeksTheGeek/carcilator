// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH 200GBASE-R / 400GBASE-R / 800GBASE-R (per flow) PCS lane testbench (IEEE 802.3-2022 Clause 119, 802.3df Clause 172): the Carcilator foreign source eth_p119_src (the golden
// transmitter of crates/eth with fault injection: it is a Rust model checked against Annex 119A and 172A, not an independent SystemVerilog implementation) drives the PCS lanes, the
// foreign monitor eth_p119_mon (Pcs119Checker, rules ETH-N1..N5) judges them and ends the run after PAIRS pairs of codewords.
//
//   CFG 0 200GBASE-R, 1 400GBASE-R, 2 800GBASE-R flow 0, 3 flow 1; PERIOD pairs of codewords between marker groups (the standard: 2048 / 4096; 2047 / 2049 -> ETH-N2)
//   +FAULT=n  170 ETH-N1   172 ETH-N3   173 ETH-N4   174 ETH-N5
`timescale 1ps/1ps

module tb;
  parameter int CFG = 1;
  parameter longint PAIRS = 100;
  parameter longint PERIOD = 4096;
  parameter longint WATCH_US = 40000000;

  logic clk = 1'b0;
  always #3200 clk = ~clk;

  wire [159:0] sym;
  wire start, sdone;
  eth_p119_src #(.CFG(CFG), .PAIRS(PAIRS), .PERIOD(PERIOD)) src (.clk(clk), .sym(sym), .start(start), .done(sdone));

  wire [31:0] viol;
  wire done;
  eth_p119_mon #(.CFG(CFG), .PAIRS(PAIRS)) mon (.clk(clk), .sym(sym), .start(start), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
