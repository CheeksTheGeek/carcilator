// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference transmit RS-FEC of 100GBASE-R (IEEE 802.3-2022 Clause 91), written from the clause independently of crates/eth: the 20 PCS lanes of eth_ml_tx.sv (one block per
// lane per round; the marker round is recognised by the markers on all lanes and removed), groups of four consecutive blocks are transcoded to 257-bit blocks (91.5.2.5), the 20
// markers of a marker round are mapped to 1285 bits (91.5.2.6, Figure 91-4: lanes 0..3 carry the fixed bytes of lane 0, lanes 16..19 those of lane 16, the BIP3 and BIP7 octets are
// kept, 5 pad bits 00101 / 11010 alternating) and replace the first five blocks of the codeword that starts at the marker round, 20 blocks (or 15 behind the markers) make the
// message of an RS(N,514) codeword (91.5.2.7: GF(2^10) over x^10 + x^3 + 1, g(x) = prod (x - alpha^j), j = 0..N-515, the parity symbols are the remainder of m(x) x^(N-514) divided by
// g(x), the first symbol is the highest power, the first bit of a symbol is its bit 0) and the codeword goes to 4 FEC lanes one symbol at a time round robin (91.5.2.8). `start`
// marks the first four symbols of a codeword. One codeword takes N/4 clocks to send; PCS rounds are only pulled (`pull`) while no codeword is being sent.
//
//   +FAULT=n  100 ETH-S1 parity symbol flipped in codeword 100   101 ETH-S2 FEC lanes 1 and 2 swapped   102 ETH-S3 an invalid group in codeword 100   103 ETH-S4 mapped marker M0 of PCS lane 5 wrong
//             (second marker group)   104 ETH-S6 pad not alternating (second marker group)   105 ETH-S7 BIP3 of lane 9 wrong in the third marker group  (ETH-S5: the PCS marker period, tb_rsfec ML_PERIOD)
`timescale 1ps/1ps

module eth_rsfec_tx #(
  parameter int N = 528
) (
  input  logic          clk,
  input  logic          rst_n,
  input  logic [7:0]    fault,
  input  logic [39:0]   hdr,
  input  logic [1279:0] data,
  input  logic          am_round,
  output logic          pull,
  output logic [39:0]   sym,
  output logic          start
);
  localparam integer T2 = N - 514;

  `include "eth_rs_fn.svh"
  integer state, nb, rounds, need, cwn, amn, ocnt, i, j, k, x, y, c, fb, lane;
  reg started, pad_a;
  reg [23:0] mm;
  reg [9:0] tmp, a, b2;
  reg ctl_seen;

  function automatic [23:0] am_m(input integer ln);   // {M2, M1, M0} of PCS lane ln of Table 82-2
    begin
      case (ln)
        0: am_m = 24'h2168C1;  1: am_m = 24'h8E719D;  2: am_m = 24'hE84B59;  3: am_m = 24'h7B954D;
        4: am_m = 24'h0907F5;  5: am_m = 24'hC214DD;  6: am_m = 24'h264A9A;  7: am_m = 24'h66457B;
        8: am_m = 24'h7624A0;  9: am_m = 24'hFBC968; 10: am_m = 24'h996CFD; 11: am_m = 24'h5591B9;
       12: am_m = 24'hB2B95C; 13: am_m = 24'hBDF81A; 14: am_m = 24'hCAC783; 15: am_m = 24'hCD3635;
       16: am_m = 24'h4C31C4; 17: am_m = 24'hB7D6AD; 18: am_m = 24'h2A665F; default: am_m = 24'hE5F0C0;
      endcase
    end
  endfunction

  initial begin
    rs_init;
    state = 0; rounds = 0; nb = 0; cwn = 0; amn = 0; started = 1'b0; pad_a = 1'b1; ocnt = 0; need = 4;
    pull = 1'b0; sym = 40'h0; start = 1'b0;
  end

  always @(posedge clk) begin
    if (!rst_n) begin
      pull <= 1'b0;
      state = 0;
    end else begin
      start <= 1'b0;
      if (state == 0) begin
        // ask the PCS side for one round: a one-clock pull, the round is on the lanes two clocks later
        pull <= 1'b1;
        state = 3;
      end else if (state == 3) begin
        pull <= 1'b0;
        state = 1;
      end else if (state == 1) begin
        // the round that arrived
        state = 0;
        if (am_round) begin
          for (lane = 0; lane < 20; lane = lane + 1) bip3[lane] = data[64 * lane + 24 +: 8];
          if (fault == 8'd105 && amn == 2) bip3[9] = bip3[9] ^ 8'h20;
          // map the markers (Figure 91-4)
          for (x = 0; x < 20; x = x + 1) begin
            y = (x <= 3) ? 0 : (x >= 16) ? 16 : x;
            mm = am_m(y);
            if (fault == 8'd103 && amn == 1 && x == 5) mm[0] = ~mm[0];
            for (i = 0; i < 8; i = i + 1) begin
              amp[x][i] = mm[i]; amp[x][8 + i] = mm[8 + i]; amp[x][16 + i] = mm[16 + i];
              amp[x][24 + i] = bip3[x][i];
              amp[x][32 + i] = ~mm[i]; amp[x][40 + i] = ~mm[8 + i]; amp[x][48 + i] = ~mm[16 + i];
              amp[x][56 + i] = ~bip3[x][i];
            end
          end
          for (i = 0; i < 4; i = i + 1) begin
            for (j = 0; j < 5; j = j + 1) row[i][64 * j +: 64] = amp[i + 4 * j];
            for (k = 0; k < 32; k = k + 1) amm[10 * (i + 4 * k) +: 10] = row[i][10 * k +: 10];
          end
          // pad: bit 1280 first: 00101 (leftmost bit at the highest index) = bits 1284..1280 = 0,0,1,0,1
          if (pad_a) amm[1284:1280] = 5'b00101; else amm[1284:1280] = 5'b11010;
          if (fault == 8'd104 && amn == 1) amm[1284:1280] = 5'b00101;
          if (fault == 8'd104 && amn == 0) amm[1284:1280] = 5'b00101;
          pad_a = ~pad_a;
          amn = amn + 1;
          mb = 5140'h0;
          mb[1284:0] = amm;
          nb = 0;
          need = 3;
          started = 1'b1;
          rounds = 0;
        end else if (started) begin
          for (lane = 0; lane < 20; lane = lane + 1) blk[nb * 20 + lane] = {data[64 * lane +: 64], hdr[2 * lane +: 2]};
          nb = nb + 1;
          rounds = rounds + 1;
          if (rounds == need) begin
            // transcode: 20 groups of 4 blocks (for the marker codeword: 15 groups)
            k = (need == 3) ? 15 : 20;
            for (c = 0; c < k; c = c + 1) begin
              transcode(c, (fault == 8'd102 && cwn == 100 && c == 3));
              mb[((need == 3) ? 1285 : 0) + 257 * c +: 257] = xb;
            end
            // message symbols
            for (i = 0; i < 514; i = i + 1) for (j = 0; j < 10; j = j + 1) msg[i][j] = mb[10 * i + j];
            rs_parity;
            for (i = 0; i < 514; i = i + 1) cw[i] = msg[i];
            for (i = 0; i < T2; i = i + 1) cw[514 + i] = par[T2 - 1 - i];
            if (fault == 8'd100 && cwn == 100) cw[520] = cw[520] ^ 10'h011;
            nb = 0; rounds = 0; need = 4;
            cwn = cwn + 1;
            ocnt = 0;
            state = 2;
          end
        end
      end else begin
        // output: four symbols per clock
        for (lane = 0; lane < 4; lane = lane + 1) begin
          b2 = cw[4 * ocnt + lane];
          if (fault == 8'd101) begin
            if (lane == 1) b2 = cw[4 * ocnt + 2];
            if (lane == 2) b2 = cw[4 * ocnt + 1];
          end
          sym[10 * lane +: 10] <= b2;
        end
        start <= (ocnt == 0);
        ocnt = ocnt + 1;
        if (ocnt == N / 4) state = 0;
      end
    end
  end
endmodule
