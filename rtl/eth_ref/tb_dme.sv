// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH auto-negotiation testbench (IEEE 802.3-2022 Clause 73): two reference DME transmitters (eth_dme_tx.sv: stations A and B) drive two pins; the Carcilator foreign monitor
// eth_an_mon (crates/eth-carc: DmeChecker on each pin, rules ETH-A1..A8, and with SCR = 1 the base page exchange of both stations through AnChecker, ETH-A9..A11) ends the run when both
// transmitters are done. SCR 0: a timing script (NP pages of patterns), SCR 1: the base page exchange (16 pages each). The timing knobs of eth_dme_tx.sv are plusargs.
//
//   +FAULT=n  140 ETH-A1   141 ETH-A8   150 .. 155 ETH-A9 / A10 / A11 (eth_dme_tx.sv); +DEL1 / +DEL2 -> ETH-A2, +CJ -> ETH-A3, +DOFF -> ETH-A4, +GEND -> ETH-A6, +SPANX / +T1 -> ETH-A7
`timescale 1ps/1ps

module tb;
  parameter int SCR = 0;
  parameter int NP = 40;
  parameter longint WATCH_US = 4000;

  logic rst_n = 1'b0;
  initial #100000 rst_n = 1'b1;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire dme_a, dme_b, done_a, done_b;
  eth_dme_tx #(.SCR(SCR), .NP(NP), .WHO(0)) sta_a (.rst_n(rst_n), .fault(fault), .dme(dme_a), .done(done_a));
  eth_dme_tx #(.SCR(SCR), .NP(NP), .WHO(1)) sta_b (.rst_n(rst_n), .fault(fault), .dme(dme_b), .done(done_b));

  wire [31:0] viol;
  wire done;
  eth_an_mon #(.EXCHANGE(SCR == 0 ? 0 : 1)) mon (.dme_a(dme_a), .dme_b(dme_b), .ext_done(done_a & done_b), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
