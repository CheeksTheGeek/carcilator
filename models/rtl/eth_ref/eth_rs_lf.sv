// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of the link fault response of the Reconciliation Sublayer (IEEE 802.3-2022 46.3.4, Figure 46-11): the receive path decides link_fault from the Sequence
// ordered sets it receives (four of one type, never 128 or more 32-bit transfers apart), the transmit path then replaces what the MAC sends: Remote Fault ordered sets while link_fault is
// Local Fault, Idle while it is Remote Fault or Link Interruption; the MAC's characters pass otherwise. One 64-bit column per clock = two 32-bit transfers (lanes 0..3, then 4..7).
//
//   fault: 70 ETH-X9   Local Fault is ignored (the MAC's idles pass: no Remote Fault is sent)
//          71 ETH-X10  while link_fault is Remote Fault the RS sends Local Fault ordered sets instead of Idle
//          72 ETH-X10  while link_fault is Link Interruption the RS sends Remote Fault ordered sets instead of Idle
`timescale 1ps/1ps

module eth_rs_lf (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic [63:0] rx_d,
  input  logic [7:0]  rx_c,
  input  logic [63:0] mac_d,
  input  logic [7:0]  mac_c,
  output logic [63:0] tx_d,
  output logic [7:0]  tx_c
);
  integer st;        // link_fault: 0 Ok, 1 Local Fault, 2 Remote Fault, 3 Link Interruption
  integer seq_cnt, last, col_cnt, h, ty;
  reg [31:0] w;
  reg [3:0] wc;
  reg [63:0] d;
  reg [7:0] c;

  initial begin
    st = 0; seq_cnt = 0; last = 0; col_cnt = 0;
    tx_d = 64'h0707070707070707; tx_c = 8'hFF;
  end

  always @(posedge clk) begin
    if (!rst_n) begin
      tx_d <= 64'h0707070707070707;
      tx_c <= 8'hFF;
    end else begin
      d = mac_d; c = mac_c;
      // what the RS sends this clock follows link_fault as it stood after the previous column
      if (st == 1 && fault != 8'd70) begin
        d = {2{8'h02, 8'h00, 8'h00, 8'h9C}}; c = 8'h11;
      end else if (st == 2) begin
        if (fault == 8'd71) begin d = {2{8'h01, 8'h00, 8'h00, 8'h9C}}; c = 8'h11; end
        else begin d = 64'h0707070707070707; c = 8'hFF; end
      end else if (st == 3) begin
        if (fault == 8'd72) begin d = {2{8'h02, 8'h00, 8'h00, 8'h9C}}; c = 8'h11; end
        else begin d = 64'h0707070707070707; c = 8'hFF; end
      end
      tx_d <= d; tx_c <= c;
      // the receive side: one evaluation per 32-bit transfer
      for (h = 0; h < 2; h = h + 1) begin
        w = rx_d[32 * h +: 32]; wc = rx_c[4 * h +: 4];
        ty = 0;
        if (wc == 4'b0001 && w[7:0] == 8'h9C && w[15:8] == 8'h00 && w[23:16] == 8'h00 && w[31:24] >= 8'h01 && w[31:24] <= 8'h03) ty = w[31:24];
        if (ty != 0) begin
          seq_cnt = (last == ty) ? seq_cnt + 1 : 1;
          last = ty; col_cnt = 0;
          if (seq_cnt >= 4) st = ty;
        end else begin
          col_cnt = col_cnt + 1;
          if (col_cnt > 127) begin st = 0; seq_cnt = 0; last = 0; end
        end
      end
    end
  end
endmodule
