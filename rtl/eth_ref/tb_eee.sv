// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH EEE testbench (IEEE 802.3-2022 49.2.13.3.1, Figure 49-12, Table 49-2): the reference LPI transmitter (eth_eee_tx.sv) with the LPI request asserted at clock REQ_START for
// REQ_LEN clocks, judged by the Carcilator foreign monitor eth_eee_mon (crates/eth-carc: LpiTxChecker, rules ETH-E1..E6; the state, tx_mode, request and blocks are the interface).
// The timer parameters are in clocks of 6.4 ns: the limits of Table 49-2 are TSL 766 .. 796, TQL 265625 .. 281250, T1U 172 .. 203, TWL 1704 .. 1734 clocks (4.9 .. 5.1 us,
// 1.7 .. 1.8 ms, 1.1 .. 1.3 us, 10.9 .. 11.1 us).
//
//   +FAULT=n  120 ETH-E5   121 ETH-E6   122 ETH-E5   123 ETH-E6 (eth_eee_tx.sv); timer limits: TSL / TQL / T1U / TWL below or above the range -> ETH-E1 / E2 / E3 / E4
`timescale 1ps/1ps

module tb;
  parameter int TSL = 781;
  parameter int TQL = 273438;
  parameter int T1U = 188;
  parameter int TWL = 1719;
  parameter longint REQ_START = 300;
  parameter longint REQ_LEN = 600000;
  parameter longint WATCH_US = 100000;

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

  longint cyc = 0;
  logic lpi_req = 1'b0;
  logic ext_done = 1'b0;
  logic lpi_req_d = 1'b0;      // the request the transmitter saw when it sent the block that the monitor sees one clock later
  always @(posedge clk) begin
    cyc <= cyc + 1;
    lpi_req_d <= lpi_req;
    lpi_req <= (cyc >= REQ_START) && (cyc < REQ_START + REQ_LEN);
    ext_done <= (cyc > REQ_START + REQ_LEN + 30000);
  end

  wire [2:0] st;
  wire [1:0] mode, hdr;
  wire [63:0] data;
  wire valid;
  eth_eee_tx #(.TSL(TSL), .TQL(TQL), .T1U(T1U), .TWL(TWL)) tx (.clk(clk), .rst_n(rst_n), .fault(fault), .lpi_req(lpi_req), .st(st), .mode(mode), .hdr(hdr), .data(data), .valid(valid));

  wire [31:0] viol;
  wire done;
  eth_eee_mon mon (.clk(clk), .st(st), .mode(mode), .lpi_req(lpi_req_d), .hdr(hdr), .data(data), .valid(valid), .ext_done(ext_done), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
