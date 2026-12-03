// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH 25GBASE-R RS-FEC testbench (IEEE 802.3-2022 Clause 108): the reference PCS block source (eth_ml_tx.sv with one lane and no markers) -> the reference transmit RS-FEC
// (eth_rs25_tx.sv: transcoding, codeword marker every CWP-th codeword, RS(528,514)) -> the Carcilator foreign monitor eth_rs25_mon (crates/eth-carc: Rs25Checker, rules ETH-Q1..Q4,
// the decoded blocks through the Clause 49 rules); it ends the run after MAXC codewords.
//
//   +FAULT=n  110 ETH-Q1   111 ETH-Q2   112 ETH-Q3 (eth_rs25_tx.sv);  ETH-Q4: CWP = 1023 or 1025
`timescale 1ps/1ps

module tb;
  parameter int CWP = 1024;
  parameter longint MAXC = 2200;
  parameter longint WATCH_US = 4000000;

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

  wire [1:0] hdr;
  wire [63:0] data;
  wire pull;
  eth_ml_tx #(.LANES(1), .FREE(0), .PERIOD(1073741823), .ROT(0), .SKEW_LANE(0), .SKEW_N(0)) src (.clk(clk), .rst_n(rst_n), .fault(8'd0), .pull(pull), .hdr(hdr), .data(data), .am_round());

  wire [39:0] sym;
  wire start;
  eth_rs25_tx #(.CWP(CWP)) fec (.clk(clk), .rst_n(rst_n), .fault(fault), .hdr(hdr), .data(data), .pull(pull), .sym(sym), .start(start));

  wire [31:0] viol;
  wire done;
  eth_rs25_mon #(.CWP(CWP), .MAXC(MAXC)) mon (.clk(clk), .sym(sym), .start(start), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
