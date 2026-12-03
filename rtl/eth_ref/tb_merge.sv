// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH MAC Merge testbench (IEEE 802.3-2022 Clause 99): two reference stations (eth_merge_tx.sv) send preemptable frames in mPackets with express frames in between; station A
// also sends VN verify mPackets VGAP clocks apart, station B answers the first RESP clocks later (RESP = 0: never). The Carcilator foreign monitor eth_merge_mon (crates/eth-carc)
// assembles the XGMII frames of both directions and judges them with MergeChecker (ETH-V1..V5) and VerifyChecker (ETH-V6, verifyTime 1 ms: defined here, 1 .. 128 ms are allowed);
// it ends the run when both stations are done.
//
//   +FAULT=n  130 ETH-V1   131 ETH-V2   132 ETH-V3   133 ETH-V4   134 ETH-V5 (eth_merge_tx.sv); ETH-V6: RESP = 0 with VN = 4, VGAP below 125000 or above 187500, RESP above 15625
`timescale 1ps/1ps

module tb;
  parameter int VN = 1;
  parameter int VGAP = 156250;
  parameter int RESP = 200;
  parameter int NFR = 6;
  parameter longint WATCH_US = 400000;

  logic clk = 1'b0;
  always #3200 clk = ~clk;
  logic rst_n = 1'b0;
  initial #100000 rst_n = 1'b1;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire [63:0] a_d, b_d;
  wire [7:0] a_c, b_c;
  wire a_done, b_done;
  eth_merge_tx #(.ROLE(0), .NFR(NFR), .VN(VN), .VGAP(VGAP), .RESP(RESP)) sta_a (.clk(clk), .rst_n(rst_n), .fault(fault), .tx_d(a_d), .tx_c(a_c), .done(a_done));
  eth_merge_tx #(.ROLE(1), .NFR(NFR), .VN(VN), .VGAP(VGAP), .RESP(RESP)) sta_b (.clk(clk), .rst_n(rst_n), .fault(fault), .tx_d(b_d), .tx_c(b_c), .done(b_done));

  wire [31:0] viol;
  wire done;
  eth_merge_mon mon (.clk(clk), .a_d(a_d), .a_c(a_c), .b_d(b_d), .b_c(b_c), .ext_done(a_done & b_done), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
