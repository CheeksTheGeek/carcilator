// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH PAM4 link training testbench at the symbol level (IEEE 802.3-2022 136.8.11; V162 = 1: Clause 162 / 163): two training frame transmitters with their PMD control functions
// (eth_pam4_tx.sv around eth_pmd136.sv: stations A and B, polynomials 0 and 1) exchange PAM4 symbols, one per UI clock (100 ps here: the rate is not part of the checks); the Carcilator
// foreign monitor eth_t136_mon (crates/eth-carc: marker search, frame lock diagram, TrainChecker136 per direction K1..K8, handshake / lock bit / response judges K9..K13) ends the run when both
// transmitters sent FRAMES frames. The same PMD runs at the frame level in tb_t136t.sv (timers and diagrams).
//
//   +FAULT=n  191 ETH-K1   192 ETH-K2   193 ETH-K6   194 ETH-K7   195 ETH-K8 (eth_pam4_tx.sv);  180 ETH-K3   181 ETH-K4   182 ETH-K5   184 ETH-K10   185 ETH-K11   186 ETH-K12 (eth_pmd136.sv)
//   +WIN=n  the response window of the monitor in frames (default 3)
`timescale 1ps/1ps

module tb;
  parameter int V162 = 0;
  parameter int FRAMES = 70;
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

  wire [1:0] sym_a, sym_b;
  wire done_a, done_b;
  wire [31:0] fr_a, fr_b;
  eth_pam4_tx #(.WHO(0), .V162(V162), .LANE(0), .FRAMES(FRAMES)) sta_a (.clk(clk), .rst_n(rst_n), .fault(fault), .rx_sym(sym_b), .tx_sym(sym_a), .done(done_a), .frames(fr_a));
  eth_pam4_tx #(.WHO(1), .V162(V162), .LANE(1), .FRAMES(FRAMES)) sta_b (.clk(clk), .rst_n(rst_n), .fault(fault), .rx_sym(sym_a), .tx_sym(sym_b), .done(done_b), .frames(fr_b));

  wire [31:0] viol;
  wire done;
  eth_t136_mon #(.V162(V162), .LANE_A(0), .LANE_B(1)) mon (.clk(clk), .sym_a(sym_a), .sym_b(sym_b), .ext_done(done_a & done_b), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d frames=%0d/%0d", WATCH_US, viol, fr_a, fr_b);
    $finish;
  end
endmodule
