// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-TSN transmitting Bridge Port testbench: the reference port (tsn_port.sv: queues, strict priority, credit-based shaper, gates from tsn_gcl.sv, XGMII 64-bit at 156.25 MHz) sends the
// frames of the scenario SCN of tools/tsn/sched.txt; the Carcilator foreign monitor tsn_port_mon (crates/tsn-carc) assembles the XGMII frames, judges them with the eth
// checkers and the TSN port judge, compares the side bands with its own gate states, and ends the run.
//
//   +FAULT=n  (the rule it breaks, docs/ref/tsn/rules.md):  1 TSN-G1  2 TSN-G2  3 TSN-G3  4 TSN-G4  5 TSN-G5  6 TSN-S1  7 TSN-S2  8 TSN-S3  9 TSN-S4  10 TSN-C1  11 TSN-C1 (gated credit)
//   +SEED=n   shifts the schedule by 5 x (n mod 7) columns and changes the payload octets
`timescale 1ps/1ps

module tb;
  parameter int SCN = 0;
  parameter longint WATCH_US = 4000;

  // the clock starts high: rising edges at multiples of 6400 ps, so that gate operations and the base time are on edges
  logic clk = 1'b1;
  always #3200 clk = ~clk;
  logic rst_n = 1'b0;
  initial #100000 rst_n = 1'b1;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire [63:0] tx_d;
  wire [7:0] tx_c;
  wire [7:0] gate_q;
  wire [15:0] ovr_q, ccerr_q;
  wire enq_v;
  wire [2:0] enq_prio;
  wire [15:0] enq_len, enq_id;
  wire pdone;
  tsn_port #(.SCN(SCN)) port (.clk(clk), .rst_n(rst_n), .fault(fault), .tx_d(tx_d), .tx_c(tx_c), .gate_q(gate_q), .ovr_q(ovr_q), .ccerr_q(ccerr_q),
                              .enq_v(enq_v), .enq_prio(enq_prio), .enq_len(enq_len), .enq_id(enq_id), .done(pdone));

  wire [31:0] viol;
  wire done;
  tsn_port_mon #(.SCN(SCN)) mon (.clk(clk), .d(tx_d), .c(tx_c), .gate(gate_q), .ovr(ovr_q), .ccerr(ccerr_q), .enq_v(enq_v), .enq_prio(enq_prio), .enq_len(enq_len), .enq_id(enq_id),
                                 .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("TSN E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
