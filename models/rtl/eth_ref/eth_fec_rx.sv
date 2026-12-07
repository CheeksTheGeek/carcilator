// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference receive side of the BASE-R forward error correction (IEEE 802.3-2022 Clause 74: 10GBASE-R, 25GBASE-R, 40GBASE-R, 100GBASE-R), written from the clause independently
// of crates/eth: one FEC block of 2112 bits per `start` (the candidate block the synchroniser tests): the PN-2112 scrambler removed (74.7.4.4.1: 1 + x^39 + x^58, free running from
// S57 = 1, S(i-1) = Si xor 1), the parity checked against g(x) = x^32 + x^23 + x^21 + x^11 + x^2 + 1 (74.7.1), a burst of up to 11 bits corrected by error trapping (the syndrome is divided by
// x until it fits in 11 bits), the 32 blocks restored from the 65-bit words (74.7.4.2: T' = T xor payload bit 8 is the second sync bit, 1 data, 0 control) and, with the error indication
// enabled (FEC_Enable_Error_to_PCS), the sync bits set to 11 in an uncorrectable block (74.7.4.5 b): blocks 1, 9, 17, 25 and 32 for 10GBASE-R and 25GBASE-R, all 32 for 40GBASE-R and
// 100GBASE-R; the FEC lock state diagram (74.10.3 Figure 74-11: n = 4 blocks with good parity lock, m = 8 in a row with bad parity unlock) steps once per tested block.
//
//   +PHY=n (0: 10GBASE-R / 25GBASE-R, 1: 40GBASE-R / 100GBASE-R)  +IND=n (error indication)  +LOCKN=n +LOCKM=n (4 / 8)
//   +FAULT=n  250 ETH-F5 the decoder corrects bursts of at most 10 bits   251 ETH-F4 no error indication   252 ETH-F4 a corrected block is marked
`timescale 1ps/1ps

module eth_fec_rx (
  input  logic          clk,
  input  logic [7:0]    fault,
  input  logic          start,
  input  logic [2111:0] rx,
  output logic [2111:0] out,
  output logic          lock,
  output logic          valid
);
  localparam [31:0] GLOW = 32'h00A00805;
  localparam [32:0] GFULL = {1'b1, GLOW};
  reg [2111:0] pn;
  reg [57:0] s;
  reg [2111:0] v;
  reg [31:0] r, rem;
  reg [32:0] t;
  reg fb, pg, uncorr, corrected, done;
  integer i, j, k, len, power, lockn, lockm, phy, ind, pv, good, invalid, maxb;
  reg [63:0] pay;
  reg w0;
  reg [1:0] hdr;
  reg [1:0] outbit;

  initial begin
    for (i = 0; i < 58; i = i + 1) s[i] = (((57 - i) % 2) == 0);
    for (i = 0; i < 2112; i = i + 1) begin
      pn[i] = s[38] ^ s[57];
      outbit[0] = pn[i];
      s = {s[56:0], outbit[0]};
    end
    lockn = 4; lockm = 8; phy = 0; ind = 1; good = 0; invalid = 0; maxb = 11;
    if ($value$plusargs("LOCKN=%d", pv)) lockn = pv;
    if ($value$plusargs("LOCKM=%d", pv)) lockm = pv;
    if ($value$plusargs("PHY=%d", pv)) phy = pv;
    if ($value$plusargs("IND=%d", pv)) ind = pv;
    lock = 1'b0; valid = 1'b0; out = 2112'd0;
  end

  // the remainder of x^32 v(x) mod g(x), the first bit the highest power
  function automatic [31:0] remainder(input [2111:0] bits);
    reg [31:0] rr;
    reg f;
    integer ii;
    begin
      rr = 32'd0;
      for (ii = 0; ii < 2112; ii = ii + 1) begin
        f = rr[31] ^ bits[ii];
        rr = {rr[30:0], 1'b0};
        if (f) rr = rr ^ GLOW;
      end
      remainder = rr;
    end
  endfunction

  always @(posedge clk) begin
    valid <= 1'b0;
    if (start) begin
      v = rx ^ pn;
      rem = remainder(v);
      pg = (rem == 32'd0);
      uncorr = 1'b0; corrected = 1'b0;
      if (!pg) begin
        // the true syndrome is (c x^32 mod g) x^-32
        t = {1'b0, rem};
        for (j = 0; j < 32; j = j + 1) t = t[0] ? ((t ^ GFULL) >> 1) : (t >> 1);
        done = 1'b0;
        maxb = (fault == 8'd250) ? 10 : 11;
        for (j = 0; j < 2112 && !done; j = j + 1) begin
          if (t < (33'd1 << maxb)) begin
            len = 0;
            for (k = 0; k < 33; k = k + 1) if (t[k]) len = k + 1;
            if (j + len <= 2112) begin
              for (k = 0; k < len; k = k + 1) if (t[k]) begin power = j + k; v[2111 - power] = ~v[2111 - power]; end
              corrected = 1'b1;
            end
            done = 1'b1;
          end else t = t[0] ? ((t ^ GFULL) >> 1) : (t >> 1);
        end
        if (!corrected) uncorr = 1'b1;
      end
      // the 32 blocks
      for (k = 0; k < 32; k = k + 1) begin
        for (i = 0; i < 64; i = i + 1) pay[i] = v[65 * k + 1 + i];
        w0 = v[65 * k];
        hdr = (w0 ^ pay[8]) ? 2'b10 : 2'b01;
        if (ind && uncorr && fault != 8'd251 && (phy == 1 || k == 0 || k == 8 || k == 16 || k == 24 || k == 31)) hdr = 2'b11;
        if (fault == 8'd252 && corrected && k == 0) hdr = 2'b11;
        out[66 * k +: 66] <= {pay, hdr};
      end
      // Figure 74-11: one test per block
      if (pg) begin
        good = good + 1; invalid = 0;
        if (good >= lockn) lock <= 1'b1;
      end else begin
        invalid = invalid + 1; good = 0;
        if (!lock || invalid >= lockm) begin lock <= 1'b0; invalid = 0; end
      end
      valid <= 1'b1;
    end
  end
endmodule
