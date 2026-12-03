// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH multi-lane PCS testbench (IEEE 802.3-2022 Clause 82): the reference transmit side (eth_ml_tx.sv: 64B/66B stream distributed to 4 or 20 PCS lanes with alignment markers
// and BIP3) -> the Carcilator foreign monitor eth_ml_mon4 / eth_ml_mon20 (crates/eth-carc: markers, lane numbers, BIP3, skew, then the aggregate stream through the Clause 49 block
// rules); it ends the run after MAXR rounds (three marker periods and a little more).
//
//   LANES 4 (40GBASE-R) or 20 (100GBASE-R); ROT lane rotation; SKEW_LANE / SKEW_N: lane SKEW_LANE is SKEW_N blocks late (at most 28 at 40GBASE-R, 14 at 100GBASE-R);
//   +FAULT=n  80 ETH-L1   81 ETH-L2   82 ETH-L3   83 ETH-L4   (eth_ml_tx.sv); skew over the limit: SKEW_N = 29 / 15 -> ETH-L5
`timescale 1ps/1ps

module tb;
  parameter int LANES = 4;
  parameter int ROT = 0;
  parameter int SKEW_LANE = 1;
  parameter int SKEW_N = 0;
  parameter longint MAXR = 50000;
  parameter longint WATCH_US = 4000;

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

  wire [2*LANES-1:0] hdr;
  wire [64*LANES-1:0] data;
  eth_ml_tx #(.LANES(LANES), .ROT(ROT), .SKEW_LANE(SKEW_LANE), .SKEW_N(SKEW_N)) tx (.clk(clk), .rst_n(rst_n), .fault(fault), .pull(1'b0), .hdr(hdr), .data(data), .am_round());

  wire [31:0] viol;
  wire done;
  generate
    if (LANES == 4) begin : g4
      eth_ml_mon4 #(.MAXR(MAXR)) mon (.clk(clk), .hdr(hdr), .data(data), .viol(viol), .done(done));
    end else begin : g20
      eth_ml_mon20 #(.MAXR(MAXR)) mon (.clk(clk), .hdr(hdr), .data(data), .viol(viol), .done(done));
    end
  endgenerate

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
