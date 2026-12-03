// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH RS-FEC testbench (IEEE 802.3-2022 Clause 91, 100GBASE-R): the reference PCS lanes (eth_ml_tx.sv, 20 lanes, one round per pull) -> the reference transmit RS-FEC
// (eth_rsfec_tx.sv: transcoding, marker mapping, RS(N,514), distribution to 4 FEC lanes) -> the Carcilator foreign monitor eth_rsfec_mon (crates/eth-carc: RsChecker, rules ETH-S1..S7,
// the decoded blocks through the Clause 49 rules); it ends the run after MAXC codewords.
//
//   N = 528 (RS(528,514), 100GBASE-CR4 / KR4 / SR4) or 544 (RS(544,514), 100GBASE-KP4 / CR2 / ...)
//   +FAULT=n  100 ETH-S1   101 ETH-S2   102 ETH-S3   103 ETH-S4   104 ETH-S6   105 ETH-S7 (eth_rsfec_tx.sv); ETH-S5: ML_PERIOD = 16379 (4095 codewords between marker mappings) or 16387
`timescale 1ps/1ps

module tb;
  parameter int N = 528;
  parameter int ML_PERIOD = 16383;
  parameter longint MAXC = 8300;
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

  wire [39:0] hdr;
  wire [1279:0] data;
  wire am_round, pull;
  eth_ml_tx #(.LANES(20), .FREE(0), .PERIOD(ML_PERIOD)) pcs (.clk(clk), .rst_n(rst_n), .fault(8'd0), .pull(pull), .hdr(hdr), .data(data), .am_round(am_round));

  wire [39:0] sym;
  wire start;
  eth_rsfec_tx #(.N(N)) fec (.clk(clk), .rst_n(rst_n), .fault(fault), .hdr(hdr), .data(data), .am_round(am_round), .pull(pull), .sym(sym), .start(start));

  wire [31:0] viol;
  wire done;
  eth_rsfec_mon #(.N(N), .MAXC(MAXC)) mon (.clk(clk), .sym(sym), .start(start), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
