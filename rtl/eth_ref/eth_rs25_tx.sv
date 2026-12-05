// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference transmit RS-FEC of 25GBASE-R (IEEE 802.3-2022 Clause 108), written from the clause independently of crates/eth: a stream of 64B/66B blocks (one per pull,
// from eth_ml_tx.sv with one lane and no markers: Clause 49 blocks of Idle and frames) is transcoded four blocks at a time to 257-bit blocks (108.5.2.3 = 91.5.2.5), twenty form the
// message of an RS(528,514) codeword (108.5.2.5 = 91.5.2.7) and the codeword marker (108.5.2.4: four markers, the bits <65:2> of lane 0 of Table 82-2 and lanes 1..3 of Table 82-3
// with BIP3 0x33 and BIP7 0xCC, then a zero bit: 257 bits) replaces the first block of every CWP-th codeword (CWP = 1024 by the standard). Four symbols per clock go out, `start`
// marks the first four symbols of a codeword.
//
//   +FAULT=n  110 ETH-Q1 parity symbol flipped in codeword 100   111 ETH-Q2 an invalid group in codeword 100   112 ETH-Q3 BIP3 of the second marker is 0x34   (ETH-Q4: CWP = 1023 or 1025)
`timescale 1ps/1ps

module eth_rs25_tx #(
  parameter int CWP = 1024
) (
  input  logic          clk,
  input  logic          rst_n,
  input  logic [7:0]    fault,
  input  logic [1:0]    hdr,
  input  logic [63:0]   data,
  output logic          pull,
  output logic [39:0]   sym,
  output logic          start
);
  localparam integer N = 528;
  localparam integer T2 = 14;
  `include "eth_rs_fn.svh"

  integer state, nb, need, cwn, ocnt, i, j, k, c, cwmn;
  reg [9:0] b2;
  reg [23:0] mm;
  reg [7:0] bp3;

  initial begin
    rs_init;
    state = 0; nb = 0; cwn = 0; ocnt = 0; cwmn = 0; need = 76;
    pull = 1'b0; sym = 40'h0; start = 1'b0;
  end

  always @(posedge clk) begin
    if (!rst_n) begin
      pull <= 1'b0;
      state = 0;
    end else begin
      start <= 1'b0;
      if (state == 0) begin
        pull <= 1'b1;
        state = 3;
      end else if (state == 3) begin
        pull <= 1'b0;
        state = 1;
      end else if (state == 1) begin
        // the block that arrived
        state = 0;
        blk[nb] = {data, hdr};
        nb = nb + 1;
        if (nb == need) begin
          mb = 5140'h0;
          k = 0;
          if (need == 76) begin
            // codeword marker: lanes 0..3 {M2, M1, M0}
            bp3 = (fault == 8'd112 && cwmn == 1) ? 8'h34 : 8'h33;
            for (c = 0; c < 4; c = c + 1) begin
              mm = (c == 0) ? 24'h2168C1 : (c == 1) ? 24'hE6C4F0 : (c == 2) ? 24'h9B65C5 : 24'h3D79A2;
              for (i = 0; i < 8; i = i + 1) begin
                mb[64 * c + i] = mm[i]; mb[64 * c + 8 + i] = mm[8 + i]; mb[64 * c + 16 + i] = mm[16 + i];
                mb[64 * c + 24 + i] = bp3[i];
                mb[64 * c + 32 + i] = ~mm[i]; mb[64 * c + 40 + i] = ~mm[8 + i]; mb[64 * c + 48 + i] = ~mm[16 + i];
              end
            end
            // BIP7 = 0xCC: bits 2, 3, 6, 7 set (octet LSB first)
            for (c = 0; c < 4; c = c + 1) for (i = 0; i < 8; i = i + 1) mb[64 * c + 56 + i] = (8'hCC >> i) & 1'b1;
            mb[256] = 1'b0;
            cwmn = cwmn + 1;
            k = 257;
          end
          for (c = 0; c < nb / 4; c = c + 1) begin
            transcode(c, (fault == 8'd111 && cwn == 100 && c == 3));
            mb[k + 257 * c +: 257] = xb;
          end
          for (i = 0; i < 514; i = i + 1) for (j = 0; j < 10; j = j + 1) msg[i][j] = mb[10 * i + j];
          rs_parity;
          for (i = 0; i < 514; i = i + 1) cw[i] = msg[i];
          for (i = 0; i < T2; i = i + 1) cw[514 + i] = par[T2 - 1 - i];
          if (fault == 8'd110 && cwn == 100) cw[520] = cw[520] ^ 10'h011;
          cwn = cwn + 1;
          need = (cwn % CWP == 0) ? 76 : 80;
          nb = 0;
          ocnt = 0;
          state = 2;
        end
      end else begin
        for (c = 0; c < 4; c = c + 1) begin
          b2 = cw[4 * ocnt + c];
          sym[10 * c +: 10] <= b2;
        end
        start <= (ocnt == 0);
        ocnt = ocnt + 1;
        if (ocnt == N / 4) state = 0;
      end
    end
  end
endmodule
