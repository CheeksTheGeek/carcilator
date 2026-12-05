// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH 10GBASE-KR link training testbench (IEEE 802.3-2022 72.6.10): two reference training frame transmitters (eth_kr_train.sv: stations A and B) send a bit per UI clock;
// the Carcilator foreign monitor eth_train_mon (crates/eth-carc: frame lock diagram, TrainChecker on each direction, rules ETH-R1..R5, HandshakeChecker on the request / status
// protocol of both directions, ETH-R6 / R7) ends the run when both transmitters sent FRAMES frames. The UI clock is 100 ps here (the rate is not part of the checks).
//
//   +FAULT=n  160 ETH-R1   161 ETH-R2   162 ETH-R3   163 ETH-R4   164 ETH-R5   165 ETH-R6   166 ETH-R7 (eth_kr_train.sv)
`timescale 1ps/1ps

module tb;
  parameter int FRAMES = 30;
  parameter longint WATCH_US = 4000;

  logic clk = 1'b0;
  always #50 clk = ~clk;
  logic rst_n = 1'b0;
  initial #1000 rst_n = 1'b1;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire bit_a, bit_b, done_a, done_b;
  wire [15:0] cu_a, st_a, cu_b, st_b;
  eth_kr_train #(.WHO(0), .FRAMES(FRAMES)) sta_a (.clk(clk), .rst_n(rst_n), .fault(fault), .p_cu(cu_b), .p_st(st_b), .bit_o(bit_a), .done(done_a), .cu_o(cu_a), .st_o(st_a));
  eth_kr_train #(.WHO(1), .FRAMES(FRAMES)) sta_b (.clk(clk), .rst_n(rst_n), .fault(fault), .p_cu(cu_a), .p_st(st_a), .bit_o(bit_b), .done(done_b), .cu_o(cu_b), .st_o(st_b));

  wire [31:0] viol;
  wire done;
  eth_train_mon mon (.clk(clk), .bit_a(bit_a), .bit_b(bit_b), .ext_done(done_a & done_b), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
