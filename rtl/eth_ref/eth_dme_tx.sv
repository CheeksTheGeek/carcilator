// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference DME transmitter of Auto-Negotiation for backplane and copper cable assembly (IEEE 802.3-2022 Clause 73), written from the clause independently of crates/eth:
// the signal `dme` changes at every transition. A page is 106 transition positions of T1 = 3.2 ns (73.5.2): positions 1 and 5 of the Manchester violation delimiter, then the clock
// transition at every odd position from 9 to 105 and a data transition at the even position after it when the bit is a one (48 page bits D0 first, then the pseudo-random bit of
// Figure 73-2, x^7 + x^3 + 1); pages follow without a gap (73.5.2). The timing knobs are in ps: T1 (the position period; DEL1, DEL2 the distances p1 -> p5 and p5 -> first clock, 4 T1),
// CJ (clock spacing 2 T1 +- CJ alternating), DOFF (clock to data transition, T1), GEND (the last clock transition to the next page, 2 T1) and SPANX (added to DEL2).
// The knobs are overridden by plusargs +T1=n +DEL1=n +DEL2=n +SPANX=n +CJ=n +DOFF=n +GEND=n (ps).
// SCR selects the page script: 0 a timing script (patterns: all zero, all one, ...), 1 / 2 the base page exchange of station A / B (selector 00001, technology 25GBASE-KR | 10GBASE-KR,
// 4 pages with Ack = 0, then 8 with Ack = 1 echoing the partner's nonce; A transmits nonce 0x15, B 0x0A; NP = 0).
//
//   +FAULT=n  140 ETH-A1 no clock transition at position 41 of page 3     141 ETH-A8 the 49th bit is always 1
//             150 ETH-A9 selector 10000 (reserved) in A's base page      151 ETH-A9 technology bit A16 (reserved) set in A's base page
//             152 ETH-A10 A echoes the wrong nonce                       153 ETH-A10 A sends a non-zero echoed nonce while Ack = 0
//             154 ETH-A11 A sets Ack on its second page                  155 ETH-A11 A sends only 3 pages with Ack
`timescale 1ps/1ps

module eth_dme_tx #(
  parameter int SCR = 0,
  parameter int NP = 40,
  parameter int T1 = 3200,
  parameter int DEL1 = 12800,
  parameter int DEL2 = 12800,
  parameter int SPANX = 0,
  parameter int CJ = 0,
  parameter int DOFF = 3200,
  parameter int GEND = 6400,
  parameter int WHO = 0
) (
  input  logic       rst_n,
  input  logic [7:0] fault,
  output logic       dme,
  output logic       done
);
  reg [47:0] bits;
  reg [6:0] lfsr;
  reg rnd;
  longint t0, tc;
  integer pg, i, ack_cnt, k;
  integer t1_v, del1_v, del2_v, spanx_v, cj_v, doff_v, gend_v;

  initial begin
    dme = 1'b0; done = 1'b0; lfsr = 7'h5A;
  end

  task at(input longint tt);
    begin
      if (tt > $time) #(tt - $time);
    end
  endtask

  task tog;
    begin
      dme = ~dme;
    end
  endtask

  // the page `pg` of the script
  function automatic [47:0] page_bits(input integer p);
    reg [47:0] b;
    reg [4:0] sel, nonce, echo;
    reg [22:0] tech;
    reg ack;
    begin
      b = 48'h0;
      if (SCR == 0) begin
        case (p % 4)
          0: b = 48'h0;
          1: b = 48'hFFFFFFFFFFFF;
          2: b = 48'h5555AAAA5555;
          default: b = 48'h123456789ABC;
        endcase
      end else begin
        sel = 5'b00001;
        nonce = (WHO == 0) ? 5'h15 : 5'h0A;
        tech = 23'h0;
        tech[10] = 1'b1; tech[2] = 1'b1;                 // 25GBASE-KR and 10GBASE-KR
        ack = (p >= 4);
        if (WHO == 0 && fault == 8'd154) ack = (p >= 1);
        echo = ack ? ((WHO == 0) ? 5'h0A : 5'h15) : 5'h00;
        if (WHO == 0 && fault == 8'd150) sel = 5'b10000;
        if (WHO == 0 && fault == 8'd151) tech[16] = 1'b1;
        if (WHO == 0 && fault == 8'd152 && ack) echo = 5'h0B;
        if (WHO == 0 && fault == 8'd153 && !ack) echo = 5'h03;
        if (WHO == 0 && fault == 8'd155 && p >= 7) begin ack = 1'b0; echo = 5'h00; tech[11] = 1'b1; end   // moves on after 3 acknowledged pages
        b[4:0] = sel; b[9:5] = echo; b[12:10] = 3'b010; b[13] = 1'b0; b[14] = ack; b[15] = 1'b0; b[20:16] = nonce; b[43:21] = tech;
        b[47:44] = 4'b0000;
      end
      page_bits = b;
    end
  endfunction

  initial begin
    t1_v = T1; del1_v = DEL1; del2_v = DEL2; spanx_v = SPANX; cj_v = CJ; doff_v = DOFF; gend_v = GEND;
    if ($value$plusargs("T1=%d", t1_v)) begin end
    if ($value$plusargs("DEL1=%d", del1_v)) begin end
    if ($value$plusargs("DEL2=%d", del2_v)) begin end
    if ($value$plusargs("SPANX=%d", spanx_v)) begin end
    if ($value$plusargs("CJ=%d", cj_v)) begin end
    if ($value$plusargs("DOFF=%d", doff_v)) begin end
    if ($value$plusargs("GEND=%d", gend_v)) begin end
    wait (rst_n === 1'b1);
    #1000;
    t0 = $time;
    for (pg = 0; pg < NP; pg = pg + 1) begin
      bits = page_bits(pg);
      rnd = lfsr[0];
      lfsr = {lfsr[3] ^ lfsr[0], lfsr[6:1]};          // x^7 + x^3 + 1
      if (fault == 8'd141) rnd = 1'b1;
      // the delimiter: positions 1 and 5
      at(t0); tog;
      at(t0 + del1_v); tog;
      tc = t0 + del1_v + del2_v + spanx_v;                  // the first clock transition (position 9)
      for (i = 0; i < 49; i = i + 1) begin
        if (i > 0) tc = tc + 2 * t1_v + ((i % 2 == 1) ? cj_v : -cj_v);
        if (!(fault == 8'd140 && pg == 3 && i == 16)) begin at(tc); tog; end
        if ((i < 48) ? bits[i] : rnd) begin at(tc + doff_v); tog; end
      end
      t0 = tc + gend_v;                                 // the next page starts GEND after the last clock transition
    end
    done = 1'b1;
  end
endmodule
