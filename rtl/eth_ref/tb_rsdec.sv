// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH RS-FEC decoder (IEEE 802.3-2022 91.5.3.3 RS(528,514) / RS(544,514), 108.5.3.2 25GBASE-R RS(528,514)): the testbench is the line: random messages, the codewords of the reference
// encoder (eth_rs_fn.svh), and for every word a number of symbol errors at random positions with random nonzero values: 0 .. t, then t + 1, t + 2, t + 5 (uncorrectable). The reference decoder
// (eth_rs_dec.sv) delivers the message and flags the uncorrectable words; the Carcilator monitor eth_rsdec_mon compares them with the decoder model of crates/eth (`RsRxJudge`: ETH-S8,
// `Rs25RxJudge` with Q25 = 1: ETH-Q5).
//
//   N 528 or 544, Q25   +FAULT=n  240 / 241 / 242 (eth_rs_dec.sv)
`timescale 1ps/1ps

module tb;
  parameter int N = 528;
  parameter int Q25 = 0;
  parameter longint WATCH_US = 4000;
  localparam integer T2 = N - 514;
  localparam integer T = T2 / 2;

  logic clk = 1'b0;
  always #3200 clk = ~clk;

  `include "eth_rs_fn.svh"

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  reg [5139:0] sent;
  reg [5439:0] rxw;
  reg start, fin;
  wire [5139:0] dmsg;
  reg [9:0] msg_in [0:513];
  wire flagged, valid;
  eth_rs_dec #(.N(N)) dut (.clk(clk), .fault(fault), .start(start), .rx(rxw), .dmsg(dmsg), .flagged(flagged), .valid(valid));

  reg [31:0] r;
  function automatic [31:0] xs(input [31:0] x);
    reg [31:0] y;
    begin
      y = x ^ (x << 13);
      y = y ^ (y >> 17);
      y = y ^ (y << 5);
      xs = y;
    end
  endfunction

  integer w, ne, e, p, q, ii, jj, nwords;
  reg dup;
  integer pos [0:63];
  reg [9:0] cwx [0:543];
  initial begin
    rs_init;
    r = 32'h2545F491; start = 1'b0; fin = 1'b0; sent = 0; rxw = 0;
    nwords = T + 8 + T + 1;
    #(10 * 6400);
    for (w = 0; w < nwords; w = w + 1) begin
      // the number of errors of this word: 0 .. T, T + 1, T + 2, T + 5, then 0 .. T again
      if (w <= T) ne = w;
      else if (w == T + 1) ne = T + 1;
      else if (w == T + 2) ne = T + 2;
      else if (w == T + 3) ne = T + 5;
      else ne = (w - T - 4) % (T + 1);
      for (ii = 0; ii < 514; ii = ii + 1) begin r = xs(r); msg_in[ii] = r[9:0]; end
      for (ii = 0; ii < 514; ii = ii + 1) for (jj = 0; jj < 10; jj = jj + 1) msg[ii][jj] = msg_in[ii][jj];
      rs_parity;
      for (ii = 0; ii < 514; ii = ii + 1) cwx[ii] = msg_in[ii];
      for (ii = 0; ii < T2; ii = ii + 1) cwx[514 + ii] = par[T2 - 1 - ii];
      for (ii = 0; ii < 514; ii = ii + 1) sent[10 * ii +: 10] = msg_in[ii];
      for (e = 0; e < ne; e = e + 1) begin
        dup = 1'b1;
        while (dup) begin
          r = xs(r); p = r % N; dup = 1'b0;
          for (q = 0; q < e; q = q + 1) if (pos[q] == p) dup = 1'b1;
        end
        pos[e] = p;
        r = xs(r);
        cwx[p] = cwx[p] ^ ((r[9:0] == 10'd0) ? 10'd1 : r[9:0]);
      end
      rxw = 0;
      for (ii = 0; ii < N; ii = ii + 1) rxw[10 * ii +: 10] = cwx[ii];
      #(2 * 6400);
      start = 1'b1; #6400; start = 1'b0;
      #(4 * 6400);
    end
    fin = 1'b1;
  end


  wire [31:0] viol;
  wire done;
  eth_rsdec_mon #(.N(N), .Q25(Q25)) mon (.clk(clk), .sent(sent), .rx(rxw), .msg(dmsg), .flagged(flagged), .valid(valid), .ext_done(fin), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
