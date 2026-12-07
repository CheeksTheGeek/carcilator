// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference transmit BASE-R FEC (IEEE 802.3-2022 Clause 74): 32 scrambled 64B/66B blocks from the PCS become one FEC block of 2112 bits: each block loses its first
// sync bit and the second is XORed with payload bit 8 (the transcode bit T, 74.7.4.2), the 2080 bits go through the (2112,2080) encoder g(x) = x^32 + x^23 + x^21 + x^11 + x^2 + 1
// (Equations 74-1 to 74-3, the first bit is the highest power) and the 32 parity bits are appended; the whole 2112-bit block is scrambled with PN-2112 (74.7.4.4.1: the generator
// 1 + x^39 + x^58 from S57 = 1, S(i-1) = Si xor 1). One 66-bit block per clock goes in, one 66-bit chunk of the FEC block per clock comes out (32 chunks per block, `start` on the first).
//
//   +FAULT=n  90 ETH-F1 parity bit flipped in FEC block 10    91 ETH-F2 FEC block 10 not scrambled    92 ETH-F3 the transcode bit is the sync bit (no XOR with payload bit 8)
`timescale 1ps/1ps

module eth_fec_tx (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  input  logic [1:0]  hdr,
  input  logic [63:0] data,
  output logic [1:0]  w_hdr,
  output logic [63:0] w_data,
  output logic        start
);
  reg [65:0] inb [0:31];
  reg [2111:0] ob;
  reg [2111:0] nb;
  reg [2079:0] m;
  reg [57:0] s;
  reg [31:0] r;
  reg fb, o, t;
  integer cnt, ocnt, emitting, nblk, b, i;

  initial begin
    cnt = 0; ocnt = 0; emitting = 0; nblk = 0;
    w_hdr = 2'b00; w_data = 64'h0; start = 1'b0;
  end

  always @(posedge clk) begin
    if (rst_n) begin
      // emit the chunk of the block being sent
      if (emitting != 0) begin
        w_hdr <= ob[66 * ocnt +: 2];
        w_data <= ob[66 * ocnt + 2 +: 64];
        start <= (ocnt == 0);
        ocnt = (ocnt == 31) ? 0 : ocnt + 1;
      end
      // collect the block of this clock
      inb[cnt] = {data, hdr};
      cnt = cnt + 1;
      if (cnt == 32) begin
        cnt = 0;
        for (b = 0; b < 32; b = b + 1) begin
          t = inb[b][1] ^ inb[b][10];                 // SH.1 xor payload bit 8
          if (fault == 8'd92) t = inb[b][1];
          m[65 * b] = t;
          for (i = 0; i < 64; i = i + 1) m[65 * b + 1 + i] = inb[b][2 + i];
        end
        r = 32'h0;
        for (i = 0; i < 2080; i = i + 1) begin
          fb = r[31] ^ m[i];
          r = {r[30:0], 1'b0};
          if (fb) r = r ^ 32'h00A00805;
        end
        nb = 2112'h0;
        nb[2079:0] = m;
        for (i = 0; i < 32; i = i + 1) nb[2080 + i] = r[31 - i];
        if (fault == 8'd90 && nblk == 10) nb[2100] = ~nb[2100];
        // PN-2112
        s = 58'h0;
        for (i = 0; i < 58; i = i + 1) s[i] = ((57 - i) % 2 == 0);
        for (i = 0; i < 2112; i = i + 1) begin
          o = s[38] ^ s[57];
          s = {s[56:0], o};
          if (!(fault == 8'd91 && nblk == 10)) nb[i] = nb[i] ^ o;
        end
        ob = nb;
        nblk = nblk + 1;
        emitting = 1;
        ocnt = 0;
      end
    end
  end
endmodule
