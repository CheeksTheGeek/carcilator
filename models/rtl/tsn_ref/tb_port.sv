// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-TSN transmitting Bridge Port testbench: the reference port (tsn_port.sv: ingress stage, Talker shapers, queues, strict priority, credit-based shaper, gates from tsn_gcl.sv,
// frame preemption, XGMII 64-bit at 156.25 MHz) sends the frames of the scenario SCN of tools/tsn/sched.txt; the Carcilator foreign monitor tsn_port_mon (crates/tsn-carc) assembles the
// XGMII frames, judges them with the eth checkers and the TSN judges, compares the side bands with its own gate states, and ends the run.
//
//   +FAULT=n  (the rule it breaks, docs/ref/tsn/rules.md; the numbers are listed in tsn_port.sv)
//   +SEED=n   shifts the schedule by 5 x (n mod 7) columns, changes the payload octets, and (n = 1 .. 20) selects the generated scenario variant of tools/tsn/sched_seeds.txt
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
  wire rx_v, rx_de, tk_v, hold_req, rel_req;
  wire [15:0] rx_id, rxc_v, tk_stream, tk_msdu;
  wire [3:0] rx_dec, rx_ipv, rx_q;
  wire [7:0] rxc_i;
  wire [2:0] tk_prio;
  wire [63:0] tk_slope;
  wire pdone;
  tsn_port #(.SCN(SCN)) port (.clk(clk), .rst_n(rst_n), .fault(fault), .tx_d(tx_d), .tx_c(tx_c), .gate_q(gate_q), .ovr_q(ovr_q), .ccerr_q(ccerr_q),
                              .enq_v(enq_v), .enq_prio(enq_prio), .enq_len(enq_len), .enq_id(enq_id),
                              .rx_v(rx_v), .rx_id(rx_id), .rx_dec(rx_dec), .rx_ipv(rx_ipv), .rx_de(rx_de), .rx_q(rx_q), .rxc_i(rxc_i), .rxc_v(rxc_v),
                              .tk_v(tk_v), .tk_stream(tk_stream), .tk_prio_o(tk_prio), .tk_msdu(tk_msdu), .tk_slope(tk_slope), .hold_req(hold_req), .rel_req(rel_req), .done(pdone));

  wire [31:0] viol;
  wire done;
  tsn_port_mon #(.SCN(SCN)) mon (.clk(clk), .d(tx_d), .c(tx_c), .gate(gate_q), .ovr(ovr_q), .ccerr(ccerr_q), .enq_v(enq_v), .enq_prio(enq_prio), .enq_len(enq_len), .enq_id(enq_id),
                                 .rx_v(rx_v), .rx_id(rx_id), .rx_dec(rx_dec), .rx_ipv(rx_ipv), .rx_de(rx_de), .rx_q(rx_q), .rxc_i(rxc_i), .rxc_v(rxc_v),
                                 .tk_v(tk_v), .tk_stream(tk_stream), .tk_prio(tk_prio), .tk_msdu(tk_msdu), .tk_slope(tk_slope), .hold_req(hold_req), .rel_req(rel_req),
                                 .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("TSN E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
