// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference transmit PCS of 10GBASE-R (IEEE 802.3-2022 Clause 49): the 64-bit XGMII column (two transfers: eight lanes) becomes a 66-bit block (49.2.4.3
// Figure 49-7: ENCODE of eth_pcs_fn.svh), the 64-bit payload is scrambled with 1 + x^39 + x^58 (49.2.6, Figure 49-8: out = in ^ s[38] ^ s[57], the register takes the output), the
// sync header bypasses the scrambler. One block per clock (156.25 MHz x 66 bits = 10.3125 Gb/s): `hdr` / `data` are the block as the PMA service interface of an external
// gearbox takes it.
//
//   +FAULT=n (the rule it breaks, docs/ref/eth/rules.md; blocks are counted from reset, block 10 is in the idle period before the first frame):
//        40 ETH-P1 sync header 11 (block 10)             41 ETH-P2 reserved block type 0x00 (block 10)      42 ETH-P3 control code 0x07 in an idle block (block 10)
//        43 ETH-P4 ordered set with O code 0xF (block 10) 44 ETH-P5 the first Terminate block is an idle block 45 ETH-P6 a blank bit set in the first Terminate block of lanes 0..6
//        46 ETH-P7 the scrambler taps are 1 + x^40 + x^58
`timescale 1ps/1ps

module eth_pcs_tx (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic [63:0] xd,
  input  logic [7:0]  xc,
  output logic [1:0]  hdr,
  output logic [63:0] data
);
  `include "eth_pcs_fn.svh"

  reg [57:0] s;
  integer bn, tcount, i, tap, k;
  reg [65:0] e;
  reg [63:0] p, sc;
  reg [1:0] h;
  reg x;
  reg blank_done;

  initial begin
    s = 58'h155555555555555;
    bn = 0; tcount = 0; blank_done = 1'b0;
    hdr = 2'b01;
    data = 64'h0;
  end

  // the PCS keeps transmitting scrambled idle blocks during reset (the MAC presents idle characters): the line is never an undecodable constant
  always @(posedge clk) begin
    begin
      e = pcs_enc(xd, xc);
      h = e[65:64];
      p = e[63:0];
      if (h == 2'b01 && (p[7:0] == 8'h87 || p[7:0] == 8'h99 || p[7:0] == 8'hAA || p[7:0] == 8'hB4 || p[7:0] == 8'hCC || p[7:0] == 8'hD2 || p[7:0] == 8'hE1 || p[7:0] == 8'hFF)) begin
        tcount = tcount + 1;
        if (fault == 8'd44 && tcount == 2) begin h = 2'b01; p = 64'h1E; end
        else if (fault == 8'd45 && !blank_done && p[7:0] != 8'hFF) begin
          case (p[7:0])
            8'h87: k = 0;
            8'h99: k = 1;
            8'hAA: k = 2;
            8'hB4: k = 3;
            8'hCC: k = 4;
            8'hD2: k = 5;
            default: k = 6;
          endcase
          p[8 + 8 * k] = 1'b1;
          blank_done = 1'b1;
        end
      end
      if (bn == 10) begin
        if (fault == 8'd41) begin h = 2'b01; p[7:0] = 8'h00; end
        if (fault == 8'd42) begin h = 2'b01; p = 64'h1E; p[35:29] = 7'h07; end
        if (fault == 8'd43) begin h = 2'b01; p = 64'h4B; p[31:24] = 8'h01; p[35:32] = 4'hF; end
      end
      tap = (fault == 8'd46) ? 39 : 38;
      for (i = 0; i < 64; i = i + 1) begin
        x = p[i] ^ s[tap] ^ s[57];
        s = {s[56:0], x};
        sc[i] = x;
      end
      if (bn == 10 && fault == 8'd40) h = 2'b11;
      hdr <= h;
      data <= sc;
      bn = bn + 1;
    end
  end
endmodule
