// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// HDMI 2.1 Fixed Rate Link source, written from the HDMI Specification Version 2.1 text (sections 6.4.2, 6.5, 10.4.1), independent of crates/hdmi/src/frl: link training over a byte
// register bus (the SCDC), link training patterns, and the FRL stream (packets, Super Blocks with Reed-Solomon parity, lanes, scrambling, 16b18b). Not synthesizable (behavioural
// tasks over arrays), one 18 bit character per lane per clock: the clock is the FRL character clock and the lanes are parallel words (no serialisation, no lane skew).
//
// The 16b18b data code map is NOT the HDMI one (the real tables are in a companion spreadsheet that was not available): both this file and the Rust model build the SAME documented
// construction (crates/hdmi/src/frl/c16b18b.rs header, docs/ref/hdmi/README-frl.md): good words, balanced words ascending, then positive-disparity words by disparity then value.
//
// Time is scaled: CPM clock cycles are one "specification millisecond" (the timers of Table 6-34 are 2 ms / 10 ms / 200 ms); the Rust checker divides its limits by the same scale.
//
// Tri-Byte stream of the video (the same description is implemented in crates/hdmi2-carc/src/frl.rs): line ln of NLINES (then the frame repeats), PRNG = xorshift32 (x ^= x << 13;
// x ^= x >> 17; x ^= x << 5; byte = x[23:16]) seeded by SEED. BLANK item: N1 = 12 + ln%4 control characters (hs 0, vs ln==0, CTL 0000); if ln is even: an island: 8 preamble characters
// (hs 0, vs, CTL 0101), 2 island guard characters, P = 1 + ln%3 packets of 32 island characters (character c: n0 = (c != 0 ? 8 : 0) | (byte & 1) << 2, n1 = byte & 15, n2 = byte & 15, drawn
// in the order n0, n1, n2), 2 island guard characters; then 12 control characters (hs 1, vs 0, CTL 0000), 8 preamble characters (hs 1, vs 0, CTL 0001). ACTIVE item: 2 video guard
// characters and HACT Tri-Bytes (three bytes drawn per Tri-Byte).
`timescale 1ps/1ps

module frl_src #(
  parameter int LANES = 4,
  parameter int RATE0 = 6,            // FRL_Rate the source starts with (the highest it supports)
  parameter int CPM = 600,            // clock cycles per specification millisecond (scaled)
  parameter int HACT = 12,            // Tri-Bytes of active video per line
  parameter int NLINES = 4,
  parameter int VIDEO_SBS = 20,       // Super Blocks of video to send after FRL_start
  parameter int ACC_CYC = 12,         // clock cycles per register bus access of the sink (the poll interval is shortened by the access time)
  parameter longint RUN_CYC = 3000000 // run budget in clock cycles
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [31:0] seed,
  input  logic [7:0]  fault,
  // byte register bus to the SCDC
  output logic        scdc_req,
  output logic        scdc_we,
  output logic [7:0]  scdc_addr,
  output logic [7:0]  scdc_wdata,
  input  logic        scdc_ack,
  input  logic [7:0]  scdc_rdata,
  // the link: one 18 bit character per lane (lane l in bits 18 l + 17 : 18 l)
  output logic [71:0] chars,
  output logic        tx_valid,
  // what the transmitter does (the checker's TxAct): LTP per lane (4 bits), TxFFE per lane (2 bits), phase, FRL_Rate, finished
  output logic [15:0] ltp_o,
  output logic [7:0]  ffe_o,
  output logic [2:0]  phase_o,
  output logic [2:0]  rate_o,
  output logic        done,
  output logic [15:0] sbs_o
);
  localparam int P = 2040 / LANES;           // data periods per Super Block (680 / 510)

  // ---------------------------------------------------------------------------------------------------- 16b18b tables (construction rule, see the header)
  integer bal10 [0:1023]; integer nb10;
  integer pos10 [0:1023]; integer np10;
  integer bal8  [0:255];  integer nb8;
  integer pos8  [0:255];  integer np8;

  function automatic int ones(input integer w, input integer n);
    integer i, c;
    begin c = 0; for (i = 0; i < n; i++) c = c + ((w >> i) & 1); ones = c; end
  endfunction

  // run structure of the n bit word, bit `a` (the first one sent) is bit n-1: lead run, trail run, longest run
  function automatic bit good_word(input integer w, input integer n, input integer lead_max, input integer trail_max, input integer run_max, input bit comma_ex);
    integer i, cur, lead, mx, b, pb;
    bit ex;
    begin
      cur = 1; lead = 0; mx = 1; pb = (w >> (n - 1)) & 1;
      for (i = 1; i < n; i++) begin
        b = (w >> (n - 1 - i)) & 1;
        if (b == pb) cur = cur + 1;
        else begin if (lead == 0) lead = cur; if (cur > mx) mx = cur; cur = 1; end
        pb = b;
      end
      if (lead == 0) lead = cur;
      if (cur > mx) mx = cur;
      ex = 1'b0;
      if (comma_ex) begin
        // x x x x ~x x x x ? ?  (x = bit a, ...)
        ex = (((w >> 9) & 1) == ((w >> 8) & 1)) && (((w >> 8) & 1) == ((w >> 7) & 1)) && (((w >> 7) & 1) == ((w >> 6) & 1)) &&
             (((w >> 5) & 1) != ((w >> 6) & 1)) && (((w >> 4) & 1) == ((w >> 6) & 1)) && (((w >> 3) & 1) == ((w >> 6) & 1)) && (((w >> 2) & 1) == ((w >> 6) & 1));
      end
      good_word = (lead <= lead_max) && (cur <= trail_max) && (mx <= run_max) && !ex;
    end
  endfunction

  task automatic build_tables();
    integer w, d, pass;
    begin
      nb10 = 0; np10 = 0; nb8 = 0; np8 = 0;
      for (w = 0; w < 1024; w++) if (good_word(w, 10, 4, 3, 6, 1'b1) && ones(w, 10) == 5) begin bal10[nb10] = w; nb10 = nb10 + 1; end
      for (pass = 0; pass < 2; pass++)
        for (w = 0; w < 1024; w++) begin
          d = 2 * ones(w, 10) - 10;
          if (good_word(w, 10, 4, 3, 6, 1'b1) && d == (pass == 0 ? 2 : 4)) begin pos10[np10] = w; np10 = np10 + 1; end
        end
      for (w = 0; w < 256; w++) if (good_word(w, 8, 3, 3, 6, 1'b0) && ones(w, 8) == 4) begin bal8[nb8] = w; nb8 = nb8 + 1; end
      for (pass = 0; pass < 2; pass++)
        for (w = 0; w < 256; w++) begin
          d = 2 * ones(w, 8) - 8;
          if (good_word(w, 8, 3, 3, 6, 1'b0) && d == (pass == 0 ? 2 : 4)) begin pos8[np8] = w; np8 = np8 + 1; end
        end
    end
  endtask

  function automatic int code10(input integer v, input integer rfd);   // the 10 bit word for the 9 bit value v at running disparity rfd
    integer w;
    begin
      if (v < nb10) code10 = bal10[v];
      else begin w = pos10[v - nb10]; code10 = (rfd < 0) ? w : (~w & 1023); end
    end
  endfunction
  function automatic int code8(input integer v, input integer rmd);
    integer w;
    begin
      if (v < nb8) code8 = bal8[v];
      else begin w = pos8[v - nb8]; code8 = (rmd < 0) ? w : (~w & 255); end
    end
  endfunction

  // kind 0 data, 1 SSB, 2 SR; updates the running disparity
  task automatic enc18(input integer kind, input logic [15:0] d, inout integer rfd, output logic [17:0] c);
    integer w10, w8, rmd;
    begin
      if (kind == 0) begin
        w10 = code10(d[8:0], rfd);
        rmd = rfd + 2 * ones(w10, 10) - 10;
        w8 = code8(d[15:9], rmd);
      end else if (rfd > 0) begin
        w10 = 10'b1100000001;
        w8 = (kind == 2) ? 8'b00011110 : 8'b00010111;
      end else begin
        w10 = 10'b0011111110;
        w8 = (kind == 2) ? 8'b11100001 : 8'b11101000;
      end
      c = {w10[9:0], w8[7:0]};
      rfd = rfd + (2 * ones(w10, 10) - 10) + (2 * ones(w8, 8) - 8);
    end
  endtask

  // ---------------------------------------------------------------------------------------------------- scrambler, Reed-Solomon
  function automatic logic [15:0] lfsr16(input logic [15:0] s);       // G(x) = 1 + x^11 + x^12 + x^13 + x^16, 16 states
    logic [15:0] x; integer i;
    begin x = s; for (i = 0; i < 16; i++) x = {x[14:0], 1'b0} ^ (x[15] ? 16'h3801 : 16'h0000); lfsr16 = x; end
  endfunction
  function automatic logic [15:0] brev(input logic [15:0] s);
    integer i; logic [15:0] r;
    begin for (i = 0; i < 16; i++) r[i] = s[15 - i]; brev = r; end
  endfunction
  function automatic logic [7:0] gmul(input logic [7:0] a, input logic [7:0] b);   // GF(256), p(x) = x^8 + x^4 + x^3 + x^2 + 1
    logic [7:0] x, r; integer i;
    begin
      x = a; r = 8'h00;
      for (i = 0; i < 8; i++) begin
        if (b[i]) r = r ^ x;
        x = x[7] ? ({x[6:0], 1'b0} ^ 8'h1D) : {x[6:0], 1'b0};
      end
      gmul = r;
    end
  endfunction

  logic [15:0] lf [0:3];          // scrambler LFSRs
  integer rfd [0:3];              // running disparities

  // ---------------------------------------------------------------------------------------------------- PRNG and the Tri-Byte generator
  logic [31:0] px;
  function automatic logic [7:0] nextb();
    begin px = px ^ (px << 13); px = px ^ (px >> 17); px = px ^ (px << 5); nextb = px[23:16]; end
  endfunction

  // packet items
  logic [15:0] ibuf [0:2047];
  integer ilen, ioff, ityp;
  logic item_ok;
  integer line_no;
  logic next_is_active;
  logic first_video_item;         // fault injections apply to the first items after video starts
  logic fb, fa;                   // first blank item, first active item

  // blank Tri-Byte list (kind: 0 ctl, 1 island guard, 2 island data), compressed into ibuf
  logic [31:0] tl [0:1023];       // {8'd0, kind[3:0], 2'd0, hs, vs, ctl[3:0], n0[3:0], n1[3:0], n2[3:0]}
  integer ntl;
  task automatic tl_add(input integer kind, input logic hs, input logic vs, input logic [3:0] ctl, input logic [3:0] n0, input logic [3:0] n1, input logic [3:0] n2);
    begin tl[ntl] = {8'd0, kind[3:0], 2'd0, hs, vs, ctl, n0, n1, n2}; ntl = ntl + 1; end
  endtask
  function automatic logic [15:0] blank_word(input logic [31:0] t, input integer rc);
    logic hs, vs; logic [3:0] ctl, n0, n1, n2;
    begin
      {hs, vs, ctl, n0, n1, n2} = t[17:0];
      case (t[23:20])
        4'd0: blank_word = {4'b0000, ctl[3:2], 3'b000, ctl[1:0], rc[2:0], vs, hs};
        4'd1: blank_word = {1'b1, 1'b1, 4'b0000, 1'b1, 5'b00000, 1'b1, 1'b1, vs, hs};   // island guard: bits 15, 14, 9, 3, 2
        default: blank_word = {1'b1, 1'b0, n2, 1'b0, n1, 1'b0, n0[3:2], vs, hs};
      endcase
    end
  endfunction

  task automatic gen_blank(input integer ln);
    integer c, k, p, run, i;
    logic vs0;
    logic [3:0] a, b2, b3;
    logic [7:0] bq;
    begin
      ntl = 0; vs0 = (ln == 0);
      for (i = 0; i < 12 + ln % 4; i++) tl_add(0, 1'b0, vs0, 4'b0000, 4'd0, 4'd0, 4'd0);
      if (ln % 2 == 0) begin
        for (i = 0; i < 8; i++) tl_add(0, 1'b0, vs0, 4'b0101, 4'd0, 4'd0, 4'd0);
        tl_add(1, 1'b0, vs0, 4'd0, 4'd0, 4'd0, 4'd0);
        tl_add(1, 1'b0, vs0, 4'd0, 4'd0, 4'd0, 4'd0);
        for (p = 0; p < 1 + ln % 3; p++)
          for (c = 0; c < 32; c++) begin
            bq = nextb(); a = (c != 0 ? 4'd8 : 4'd0) | ({3'd0, bq[0]} << 2);
            bq = nextb(); b2 = bq[3:0];
            bq = nextb(); b3 = bq[3:0];
            tl_add(2, 1'b0, vs0, 4'd0, a, b2, b3);
          end
        tl_add(1, 1'b0, vs0, 4'd0, 4'd0, 4'd0, 4'd0);
        tl_add(1, 1'b0, vs0, 4'd0, 4'd0, 4'd0, 4'd0);
      end
      for (i = 0; i < 12; i++) tl_add(0, 1'b1, 1'b0, 4'b0000, 4'd0, 4'd0, 4'd0);
      for (i = 0; i < 8; i++) tl_add(0, 1'b1, 1'b0, 4'b0001, 4'd0, 4'd0, 4'd0);
      // repeat count compression
      ilen = 0; ityp = 3; k = 0;
      while (k < ntl) begin
        if (tl[k][23:20] == 4'd0) begin
          run = 1;
          while (k + run < ntl && tl[k + run][23:20] == 4'd0 && tl[k + run][17:12] == tl[k][17:12]) run = run + 1;
          if (fault == 8'd7 && fb) begin
            // fault: the first run is not compressed at all (RC = 0 characters in a row)
            for (i = 0; i < run; i++) begin ibuf[ilen] = blank_word(tl[k], 0); ilen = ilen + 1; end
          end else begin
            for (i = 0; i < run / 8; i++) begin ibuf[ilen] = blank_word(tl[k], 7); ilen = ilen + 1; end
            if (run % 8 != 0) begin ibuf[ilen] = blank_word(tl[k], run % 8 - 1); ilen = ilen + 1; end
          end
          k = k + run;
        end else begin
          ibuf[ilen] = blank_word(tl[k], 0); ilen = ilen + 1; k = k + 1;
        end
      end
      if (fault == 8'd6 && fb) ibuf[0] = ibuf[0] | 16'h0080;   // fault: a reserved bit of a control character (Table 6-37 bit 7)
      fb = 1'b0; ioff = 0; item_ok = 1'b1;
    end
  endtask

  task automatic gen_active(input integer ln);
    logic [7:0] by [0:(6 + 3 * HACT + 4)];
    integer n, i;
    begin
      n = 0;
      by[0] = 8'hAB; by[1] = 8'h55; by[2] = 8'hAB; by[3] = 8'hAB; by[4] = 8'h55; by[5] = 8'hAB; n = 6;
      if (fault == 8'd5 && fa) by[0] = 8'hAC;   // fault: wrong guard band byte
      for (i = 0; i < 3 * HACT; i++) begin by[n] = nextb(); n = n + 1; end
      if (n % 2 == 1) begin by[n] = 8'h00; n = n + 1; end
      ilen = n / 2; ityp = 2;
      for (i = 0; i < ilen; i++) ibuf[i] = {by[2 * i + 1], by[2 * i]};
      if (fault == 8'd22 && fa) ilen = ilen - 2;                                   // fault: the first line is short (a Video Blanking packet follows before the line is complete)
      if (fault == 8'd23 && fa) begin ibuf[ilen] = 16'h0000; ilen = ilen + 1; end   // fault: one character more than the zero padding case allows
      fa = 1'b0; ioff = 0; item_ok = 1'b1;
    end
  endtask

  // ---------------------------------------------------------------------------------------------------- Super Block assembly
  logic [15:0] pay [0:2007];
  logic [15:0] sbc [0:2039];
  integer sb_idx;
  integer fault_sb;               // the Super Block (in the video phase, seeded) that +FAULT=11 damages
  integer fill_pos;
  logic video_on;
  logic [31:0] gx;                // a second PRNG for the gaps and packet cuts (they are not part of the checked stream)
  integer sb_video_count;

  function automatic integer gnext();
    begin gx = gx ^ (gx << 13); gx = gx ^ (gx >> 17); gx = gx ^ (gx << 5); gnext = gx[30:8]; end
  endfunction

  task automatic put_pay(input logic [15:0] w);
    begin pay[fill_pos] = w; fill_pos = fill_pos + 1; end
  endtask
  task automatic put_gap();
    begin put_pay({6'd1, 10'd1}); end
  endtask

  task automatic fill_payload();
    integer room, take, maxd, g;
    logic [15:0] m;
    begin
      fill_pos = 0;
      if (fault == 8'd2 && sb_idx == 3) begin put_pay({6'd1, 10'd2}); put_pay(16'h1234); end   // fault: a Gap Map Length of 2 (two characters)
      while (fill_pos < 2008) begin
        room = 2008 - fill_pos;
        if (fault == 8'd4 && sb_idx == 4) begin
          if (room > 3) put_gap(); else if (room == 3) put_pay({6'd3, 10'd8}); else put_pay(16'h0000);   // fault: a packet that runs over the end of the Super Block
        end else if (!video_on) begin put_gap(); end
        else begin
          if (!item_ok) begin
            if (next_is_active) begin gen_active(line_no); next_is_active = 1'b0; end
            else begin gen_blank(line_no); next_is_active = 1'b1; end
          end
          if (room == 1) put_gap();
          else begin
            maxd = 1 + (gnext() % 1022);
            if (gnext() % 4 == 0) maxd = 1022;
            take = ilen - ioff; if (take > maxd) take = maxd; if (take > room - 1) take = room - 1;
            m = {ityp[5:0], 10'd0} | (take + 1);
            if (fault == 8'd1 && first_video_item) m = {6'd5, 10'd0} | (take + 1);                    // fault: reserved Map Type
            if (fault == 8'd3 && first_video_item && ioff == 0 && ityp == 3 && room > 3) begin put_pay({6'd2, 10'd1}); end   // fault: an Active Video packet of length 1
            put_pay(m);
            for (g = 0; g < take; g++) put_pay(ibuf[ioff + g]);
            ioff = ioff + take;
            first_video_item = 1'b0;
            if (ioff == ilen) begin
              item_ok = 1'b0;
              if (!next_is_active) begin line_no = line_no + 1; if (line_no == NLINES) line_no = 0; end
            end
            if (gnext() % 3 == 0 && fill_pos < 2008) begin
              g = 1 + gnext() % 3;
              while (g > 0 && fill_pos < 2008) begin
                put_gap();
                g = g - 1;
              end
            end
          end
        end
      end
    end
  endtask

  // character block / RS block layout of the 4 / 3 lane Super Block (6.5.4.1, 6.5.4.2): 8 byte groups alternate natural / swapped (4 lanes)
  function automatic integer rs_blk(input integer k, input integer hi);
    integer b;
    begin
      b = (2 * k + hi) % 4;
      if (LANES == 4 && ((2 * k + hi) / 8) % 2 == 1) b = b ^ 2;
      rs_blk = b;
    end
  endfunction

  task automatic build_sb();
    logic [7:0] cbb [0:1019];
    logic [7:0] r0, r1, r2, r3, fb;
    integer cb, j, r, k, c, n;
    begin
      fill_payload();
      for (cb = 0; cb < 4; cb++) begin
        for (c = 0; c < 502; c++) begin cbb[2 * c] = pay[cb * 502 + c][7:0]; cbb[2 * c + 1] = pay[cb * 502 + c][15:8]; end
        for (r = 0; r < 4; r++) begin
          r0 = 0; r1 = 0; r2 = 0; r3 = 0;
          for (j = 0; j < 1004; j++) begin
            k = cb * 510 + j / 2;
            if (rs_blk(k, j % 2) == r) begin
              fb = cbb[j] ^ r3;
              r3 = r2 ^ gmul(8'd15, fb);
              r2 = r1 ^ gmul(8'd54, fb);
              r1 = r0 ^ gmul(8'd120, fb);
              r0 = gmul(8'd64, fb);
            end
          end
          n = 0;
          for (j = 1004; j < 1020; j++) begin
            k = cb * 510 + j / 2;
            if (rs_blk(k, j % 2) == r) begin
              cbb[j] = (n == 0) ? r3 : (n == 1) ? r2 : (n == 2) ? r1 : r0;
              n = n + 1;
            end
          end
        end
        for (c = 0; c < 510; c++) sbc[cb * 510 + c] = {cbb[2 * c + 1], cbb[2 * c]};
      end
      // fault: three errors in one RS block (found by search in crates/hdmi/tests/frl_e2e_pattern.rs to be uncorrectable in this mode), not before Super Block 3
      if (fault == 8'd11 && sb_idx == fault_sb) begin
        if (LANES == 4) begin sbc[0][7:0] = sbc[0][7:0] ^ 8'h01; sbc[2][7:0] = sbc[2][7:0] ^ 8'h02; sbc[8][7:0] = sbc[8][7:0] ^ 8'h03; end
        else begin sbc[0][7:0] = sbc[0][7:0] ^ 8'h01; sbc[2][7:0] = sbc[2][7:0] ^ 8'h02; sbc[4][7:0] = sbc[4][7:0] ^ 8'h03; end
      end
      // correctable errors (seeded position, one character = two symbols in two RS blocks): +FAULT=40
      if (fault == 8'd40 && (sb_idx % 5) == 2) begin kk = 7 + (gnext() % 1000); sbc[kk] = sbc[kk] ^ 16'hA5C3; end
    end
  endtask

  // ---------------------------------------------------------------------------------------------------- the link layer, one clock = one character period
  integer per;                     // 0: marker period, 1 .. P: data period
  integer lane;
  logic [17:0] cc;
  logic [15:0] dd;
  integer kk;
  logic [3:0] ltp [0:3];           // current pattern per lane
  integer ltp_i [0:3];
  logic [15:0] pl [0:3];           // LFSR value of the pattern generators
  logic [1:0] ffe [0:3];
  logic [2:0] phase;

  task automatic link_char(input integer l);
    integer m, j2;
    logic [17:0] raw;
    begin
      if (phase == 3'd1) begin
        case (ltp[l])
          4'd0: cc = 18'd0;
          4'd1: cc = 18'h3FFFF;
          4'd2: cc = 18'd0;
          4'd3: cc = 18'h15555;
          4'd4: begin
            raw = 18'd0;
            for (j2 = 0; j2 < 18; j2++) raw[17 - j2] = (((ltp_i[l] * 18 + j2) % 256) >= 128);
            cc = raw;
          end
          default: begin
            m = ltp_i[l] % 4096;
            if (m < 4) begin pl[l] = 16'hFFFF - (ltp[l] - 5); enc18(2, 16'd0, rfd[l], cc); end
            else begin enc18(0, pl[l], rfd[l], cc); pl[l] = lfsr16(pl[l]); end
          end
        endcase
        if (fault == 8'd21 && l == 0 && ltp[l] >= 5 && ltp_i[l] == 100) cc = cc ^ 18'h4;
        ltp_i[l] = ltp_i[l] + 1;
      end else begin
        // FRL stream: marker period or data period
        if (per == 0) begin
          m = (sb_idx % 33 == 0) ? 2 : 1;
          if (fault == 8'd8 && sb_idx == 2) m = 2;   // fault: an SR where the SSB schedule has not run out
          if (fault == 8'd9 && sb_idx == 2 && l == LANES - 1) begin
            kk = 0; dd = 16'h0000;   // fault: no marker on the last lane (a data character instead)
            dd = dd ^ brev(lf[l]); lf[l] = lfsr16(lf[l]);
            enc18(0, dd, rfd[l], cc);
          end else if (m == 2) begin lf[l] = 16'hFFFF - l; enc18(2, 16'd0, rfd[l], cc); end
          else begin lf[l] = lfsr16(lf[l]); enc18(1, 16'd0, rfd[l], cc); end
        end else begin
          kk = (per - 1) * LANES + l;
          dd = sbc[kk];
          if (fault == 8'd10 && sb_idx == 2 && l == 1 && per == 100) begin
            lf[l] = lfsr16(lf[l]); enc18(1, 16'd0, rfd[l], cc);    // fault: an SSB in the middle of a Super Block
          end else begin
            dd = dd ^ brev(lf[l]); lf[l] = lfsr16(lf[l]);
            enc18(0, dd, rfd[l], cc);
          end
        end
      end
      if (fault == 8'd41 && phase >= 3'd2 && per == 50 + (seed % 400) && (sb_idx % 5) == 2 && l == (seed % LANES)) cc = cc ^ 18'h00004;   // a character bit error (+FAULT=41), seeded place
      chars[18 * l +: 18] = cc;
    end
  endtask

  // ---------------------------------------------------------------------------------------------------- link training (Table 6-34, source side) over the register bus
  localparam int S_START = 0, S_RDY = 1, S_WRATE = 2, S_TWAIT = 3, S_TRD10 = 4, S_RD41 = 5, S_RD42 = 6, S_ACT = 7, S_CLR = 8, S_PCLR = 9, S_PWAIT = 10, S_PRD = 11,
                 S_PCLRS = 12, S_FCLR = 13, S_LEG = 14, S_MON = 15, S_FIN = 16, S_STOPCLR = 17, S_CLRRD = 18;
  integer st;
  logic busy;
  integer wait_cnt, t3_cnt, cyc, mon_i;
  integer rate;
  logic [7:0] rd10, r41, r42;
  logic [3:0] req [0:3];
  integer nl, l2;
  logic all0, allf, t3_run;
  integer poll_cyc, clear_cyc, poll_at;
  localparam int MARGIN = 40 + 4 * ACC_CYC;
  logic [7:0] mon [0:10];
  logic video_started, ack_seen, wrote7;

  task automatic issue(input logic we, input logic [7:0] a, input logic [7:0] d);
    begin scdc_req <= 1'b1; scdc_we <= we; scdc_addr <= a; scdc_wdata <= d; busy <= 1'b1; end
  endtask

  integer li;
  initial build_tables();
  always @(posedge clk) begin
    if (!rst_n) begin
      scdc_req <= 1'b0; scdc_we <= 1'b0; scdc_addr <= 8'd0; scdc_wdata <= 8'd0; busy <= 1'b0;
      chars <= 72'd0; tx_valid <= 1'b0; ltp_o <= 16'd0; ffe_o <= 8'd0; phase_o <= 3'd0; rate_o <= 3'd0; done <= 1'b0; sbs_o <= 16'd0;
      st <= S_START; wait_cnt <= 0; t3_cnt <= 0; cyc <= 0; t3_run <= 1'b0;
      phase = 3'd0; per = 0; sb_idx = 0; video_on = 1'b0; item_ok = 1'b0; next_is_active = 1'b0; line_no = 0; first_video_item = 1'b1; fb = 1'b1; fa = 1'b1;
      px = (seed == 0) ? 32'd1 : seed; gx = {seed[15:0], seed[31:16]} ^ 32'h5DEECE66; if (gx == 0) gx = 32'd7;
      for (li = 0; li < 4; li++) begin ltp[li] = 4'd0; ltp_i[li] = 0; pl[li] = 16'd0; ffe[li] = 2'd0; lf[li] = 16'hFFFF - li; end
      rfd[0] = 1; rfd[1] = -1; rfd[2] = 3; rfd[3] = -3;
      fault_sb = 100000; wrote7 <= 1'b0; rate = RATE0; sb_video_count = 0; video_started = 1'b0; mon_i = 0; ack_seen = 1'b0;
      poll_cyc = (fault == 8'd14) ? 3 * CPM : 2 * CPM;
      clear_cyc = (fault == 8'd15) ? 12 * CPM : 20;
      poll_at = 0;
    end else begin
      cyc <= cyc + 1;
      if (t3_run && fault != 8'd20) t3_cnt <= t3_cnt + 1;
      if (t3_run && fault == 8'd20) t3_cnt <= 0;
      if (cyc >= RUN_CYC) st <= S_FIN;
      // --- register bus engine: a request is held until the ack
      if (busy && scdc_ack) begin scdc_req <= 1'b0; busy <= 1'b0; ack_seen <= 1'b1; end else ack_seen <= 1'b0;
      if (wait_cnt > 0) wait_cnt <= wait_cnt - 1;
      case (st)
        S_START: begin
          if (cyc == 20 + (seed % 200)) st <= (fault == 8'd12) ? S_WRATE : S_RDY;
        end
        S_RDY: begin
          if (!busy && wait_cnt == 0 && !ack_seen) issue(1'b0, 8'h40, 8'd0);
          else if (ack_seen) begin
            if (scdc_rdata[6]) st <= S_WRATE; else wait_cnt <= poll_cyc;
          end
        end
        S_WRATE: begin
          // LTS:2 -> LTS:3: FRL_Rate and FFE_Levels in one byte; TxFFE0 and no pattern on every lane
          if (!busy && !ack_seen) begin
            for (li = 0; li < 4; li++) begin ffe[li] = 2'd0; ltp[li] = 4'd0; ltp_i[li] = 0; end
            ffe_o <= 8'd0; ltp_o <= 16'd0;
            issue(1'b1, 8'h31, {4'd3, (fault == 8'd13 && !wrote7) ? 4'd7 : rate[3:0]}); if (fault == 8'd13) wrote7 <= 1'b1;
            phase = 3'd1; phase_o <= 3'd1; rate_o <= rate[2:0];
            t3_cnt <= 0; t3_run <= 1'b1;
          end else if (ack_seen) begin
            st <= S_TWAIT; poll_at <= cyc + poll_cyc - MARGIN;
          end
        end
        S_TWAIT: begin
          if (t3_cnt >= 200 * CPM - 100 && fault != 8'd20) begin st <= S_LEG; end
          else if (cyc >= poll_at && !busy && !ack_seen) begin issue(1'b0, 8'h10, 8'd0); st <= S_TRD10; poll_at <= cyc + poll_cyc - MARGIN; end
        end
        S_TRD10: begin
          if (ack_seen) begin
            rd10 <= scdc_rdata;
            if (scdc_rdata[5]) st <= S_RD41; else st <= S_TWAIT;
          end
        end
        S_RD41: begin
          if (!busy && !ack_seen) issue(1'b0, 8'h41, 8'd0);
          else if (ack_seen) begin r41 <= scdc_rdata; st <= S_RD42; end
        end
        S_RD42: begin
          if (!busy && !ack_seen) issue(1'b0, 8'h42, 8'd0);
          else if (ack_seen) begin
            r42 <= scdc_rdata;
            nl = (rate >= 3) ? 4 : 3;
            req[0] = r41[3:0]; req[1] = r41[7:4]; req[2] = scdc_rdata[3:0]; req[3] = scdc_rdata[7:4];
            all0 = 1'b1; allf = 1'b1;
            for (li = 0; li < 4; li++) if (li < nl) begin if (req[li] != 4'd0) all0 = 1'b0; if (req[li] != 4'hF) allf = 1'b0; end
            st <= S_ACT;
          end
        end
        S_ACT: begin
          if (all0) begin
            // LTS:P step 1: stop the patterns, send only Gap Characters; FLT_update is cleared by writing 1
            for (li = 0; li < 4; li++) begin ltp[li] = 4'd0; end
            ltp_o <= 16'd0;
            st <= S_PCLR;
          end else if (allf) begin
            for (li = 0; li < 4; li++) begin ltp[li] = 4'd0; ffe[li] = 2'd0; end
            ltp_o <= 16'd0; ffe_o <= 8'd0;
            st <= S_FCLR;
          end else begin
            for (li = 0; li < 4; li++) if (li < nl) begin
              if (req[li] == 4'hE) begin
                if (fault != 8'd17 && ffe[li] < 3) ffe[li] = ffe[li] + 1;
              end else if (req[li] >= 4'd1 && req[li] <= 4'd8 && fault != 8'd16 && !(req[li] == 4'd3)) begin
                // a pattern that is already running is not restarted (the checker expects a restart only after a change)
                if (ltp[li] != req[li]) begin ltp[li] = req[li]; ltp_i[li] = 0; end
              end
            end
            for (li = 0; li < 4; li++) begin ltp_o[4 * li +: 4] <= ltp[li]; ffe_o[2 * li +: 2] <= ffe[li]; end
            st <= S_CLR; wait_cnt <= clear_cyc;
          end
        end
        S_CLR: begin
          if (wait_cnt == 0 && !busy && !ack_seen) begin issue(1'b1, 8'h10, 8'h20); end
          else if (ack_seen) st <= S_TWAIT;
          else if (wait_cnt > 0 && cyc >= poll_at && !busy && !ack_seen) begin issue(1'b0, 8'h10, 8'd0); st <= S_CLRRD; poll_at <= cyc + poll_cyc - MARGIN; end   // keep polling while the clear is delayed
        end
        S_CLRRD: begin
          if (ack_seen) st <= S_CLR;
        end
        S_PCLR: begin
          if (!busy && !ack_seen) issue(1'b1, 8'h10, 8'h20);
          else if (ack_seen) begin
            t3_run <= 1'b0; phase = 3'd2; phase_o <= 3'd2; per = 0; sb_idx = 0; video_on = 1'b0;
            for (li = 0; li < 4; li++) begin lf[li] = 16'hFFFF - li; end
            build_sb();
            if (fault == 8'd18) begin video_on = 1'b1; end
            st <= S_PWAIT; poll_at <= cyc + poll_cyc - MARGIN;
          end
        end
        S_FCLR: begin
          // LTS:4: a lower rate (fault 19: the same rate again), FLT_update cleared
          if (!busy && !ack_seen) issue(1'b1, 8'h10, 8'h20);
          else if (ack_seen) begin
            if (fault != 8'd19) rate <= rate - 1;
            if (rate <= 1 && fault != 8'd19) st <= S_LEG; else st <= S_WRATE;
          end
        end
        S_PWAIT: begin
          if (cyc >= poll_at && !busy && !ack_seen) begin issue(1'b0, 8'h10, 8'd0); st <= S_PRD; poll_at <= cyc + poll_cyc - MARGIN; end
        end
        S_PRD: begin
          if (ack_seen) begin
            if (scdc_rdata[4] && !video_started) st <= S_PCLRS;
            else if (scdc_rdata[5]) begin
              // the sink asks for retraining: stop, clear FLT_update, LTS:3
              phase = 3'd1; phase_o <= 3'd1; tx_valid <= 1'b0; video_on = 1'b0; video_started <= 1'b0; st <= S_STOPCLR;
            end else st <= S_PWAIT;
          end
        end
        S_PCLRS: begin
          // FRL_start: active video may be sent; clear FRL_start by writing 1
          if (!busy && !ack_seen) issue(1'b1, 8'h10, 8'h10);
          else if (ack_seen) begin video_on = 1'b1; fault_sb = sb_idx + 2 + (seed % 3); video_started <= 1'b1; phase = 3'd3; phase_o <= 3'd3; st <= S_PWAIT; end
        end
        S_STOPCLR: begin
          if (!busy && !ack_seen) issue(1'b1, 8'h10, 8'h20);
          else if (ack_seen) st <= S_WRATE;
        end
        S_LEG: begin
          if (!busy && !ack_seen) issue(1'b1, 8'h31, 8'd0);
          else if (ack_seen) begin phase = 3'd4; phase_o <= 3'd4; tx_valid <= 1'b0; t3_run <= 1'b0; st <= S_FIN; end
        end
        S_MON: begin
          // read the character error counters and the Reed-Solomon corrections counter (0x50 .. 0x5A) in one go
          if (!busy && !ack_seen && mon_i <= 10) issue(1'b0, 8'h50 + mon_i[7:0], 8'd0);
          else if (ack_seen) begin mon[mon_i] <= scdc_rdata; mon_i <= mon_i + 1; if (mon_i == 10) st <= S_FIN; end
        end
        S_FIN: begin done <= 1'b1; end
        default: ;
      endcase
      // --- link character stream
      if (phase == 3'd1) begin
        tx_valid <= (ltp[0] != 0 || ltp[1] != 0 || ltp[2] != 0 || ltp[3] != 0);
        for (li = 0; li < 4; li++) if (li < LANES) link_char(li);
      end else if (phase == 3'd2 || phase == 3'd3) begin
        tx_valid <= 1'b1;
        for (li = 0; li < 4; li++) if (li < LANES) link_char(li);
        per = per + 1;
        if (per > P) begin
          per = 0; sb_idx = sb_idx + 1;
          if (video_on && video_started) sb_video_count = sb_video_count + 1;
          build_sb();
          if (sb_video_count >= VIDEO_SBS && st != S_MON && st != S_FIN) begin st <= S_MON; mon_i <= 0; end
        end
      end
      sbs_o <= sb_idx[15:0];
    end
  end
endmodule
