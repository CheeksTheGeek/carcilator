// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH BASE-R FEC testbench (IEEE 802.3-2022 Clause 74): the reference MAC + RS (eth_mac.sv: station A's frames) -> the reference transmit PCS (eth_pcs_tx.sv) -> the reference
// transmit FEC (eth_fec_tx.sv: transcoding, (2112,2080) parity, PN-2112) -> the Carcilator foreign monitor eth_fec_mon (crates/eth-carc: judges the FEC blocks with ETH-F1..F3, decodes
// the 64B/66B blocks, judges them with the Clause 49 rules, assembles the frames and compares them bit for bit with the schedule); it ends the run.
//
//   +FAULT=n  90 ETH-F1 (parity bit flipped in FEC block 10)   91 ETH-F2 (FEC block 10 not scrambled)   92 ETH-F3 (transcode bit is the sync bit)
`timescale 1ps/1ps

module tb;
  parameter int FRAMES = 16;
  parameter int DIC = 1;
  parameter longint WATCH_US = 400;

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

  wire [63:0] a_d;
  wire [7:0] a_c;
  wire a_done;
  wire [31:0] a_sent, a_rcvd, a_bad, a_held;
  eth_mac #(.STA(0), .DIC(DIC), .START_DELAY(40)) sta_a (.clk(clk), .rst_n(rst_n), .fault(8'd0), .tx_d(a_d), .tx_c(a_c), .rx_d(64'h0707070707070707), .rx_c(8'hFF),
                                                        .done(a_done), .sent(a_sent), .rcvd(a_rcvd), .rx_bad(a_bad), .held(a_held));
  wire [1:0] hdr;
  wire [63:0] data;
  eth_pcs_tx tx (.clk(clk), .rst_n(rst_n), .fault(8'd0), .xd(a_d), .xc(a_c), .hdr(hdr), .data(data));

  wire [1:0] w_hdr;
  wire [63:0] w_data;
  wire start;
  eth_fec_tx fec (.clk(clk), .rst_n(rst_n), .fault(fault), .hdr(hdr), .data(data), .w_hdr(w_hdr), .w_data(w_data), .start(start));

  wire [31:0] viol;
  wire done;
  eth_fec_mon #(.FRAMES(FRAMES)) mon (.clk(clk), .w_hdr(w_hdr), .w_data(w_data), .start(start), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) a_sent=%0d viol=%0d", WATCH_US, a_sent, viol);
    $finish;
  end
endmodule
