// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// hdmi_scr: the HDMI 2.0 TMDS scrambler (HDMI Specification 2.1 section 6.1.2, the 2.0 text is the same) as a character stream transformer, written from the specification text and
// independent of crates/hdmi/src/scramble.rs: it takes the canonical (1.4) TMDS characters of hdmi_src, recovers what each character carries (control code, video byte, guard band
// value, TERC4 nibble), scrambles it (Table 6-11 .. 6-17, IToggle of Table 6-15), TMDS / TERC4 encodes it again and inserts the Scrambler Synchronization Control Period (8 unscrambled
// control characters, 6.1.2.4) at the start of each field's VSYNC period. The output lags the input by DEPTH clocks (the trailing guard band of a data island and the 8 characters of
// the SSCP need look-ahead). With en = 0 it passes the characters through (delayed).
//
// fault (one defect per run, each breaks exactly one rule of docs/ref/hdmi/rules2.md; it is injected from the second field on):
//   4 HDMI2-R5   an SSCP of 7 characters           5 HDMI2-R6  one channel of one scrambled control character is unscrambled   6 HDMI2-R7   no SSCP in the fields from the second one
//   7 HDMI2-R8   channels 1 and 2 swapped in one scrambled control character              8 HDMI2-R9  IToggle inverted (ch0 code complemented) in one scrambled control character
//   9 HDMI2-R10  one video character in the other disparity group                         10 HDMI2-R11 an unscrambled leading video guard band in the scrambled stream
`timescale 1ps/1ps

module hdmi_scr #(
  parameter int VPOL = 0,        // VSYNC polarity of the stream: 0 active low
  parameter int DEPTH = 12
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic        en,         // Scrambling_Enable has been written 1 (scrambling starts at the next SSCP)
  input  logic [7:0]  fault,
  input  logic [9:0]  i0, i1, i2,
  output logic [9:0]  o0, o1, o2,
  output logic [31:0] sscps,      // SSCPs inserted
  output logic        scrambling  // the first SSCP has been sent: scrambled characters are on the wire
);
  // ---- character helpers (HDMI 1.4 5.4.2, 5.4.3, 5.4.4)
  function automatic logic is_ctl(input logic [9:0] c);
    return c == 10'b1101010100 || c == 10'b0010101011 || c == 10'b0101010100 || c == 10'b1010101011;
  endfunction
  function automatic logic [1:0] ctl_dec(input logic [9:0] c);          // {D1, D0}
    case (c)
      10'b1101010100: return 2'b00;
      10'b0010101011: return 2'b01;
      10'b0101010100: return 2'b10;
      default:        return 2'b11;
    endcase
  endfunction
  function automatic logic [9:0] ctl_enc(input logic [1:0] d);
    case (d)
      2'b00: return 10'b1101010100;
      2'b01: return 10'b0010101011;
      2'b10: return 10'b0101010100;
      default: return 10'b1010101011;
    endcase
  endfunction
  function automatic logic [9:0] terc4(input logic [3:0] d);
    case (d)
      4'd0: return 10'b1010011100;  4'd1: return 10'b1001100011;  4'd2: return 10'b1011100100;  4'd3: return 10'b1011100010;
      4'd4: return 10'b0101110001;  4'd5: return 10'b0100011110;  4'd6: return 10'b0110001110;  4'd7: return 10'b0100111100;
      4'd8: return 10'b1011001100;  4'd9: return 10'b0100111001;  4'd10: return 10'b0110011100; 4'd11: return 10'b1011000110;
      4'd12: return 10'b1010001110; 4'd13: return 10'b1001110001; 4'd14: return 10'b0101100011; default: return 10'b1011000011;
    endcase
  endfunction
  function automatic logic [3:0] terc4_dec(input logic [9:0] c);
    for (int k = 0; k < 16; k++) if (terc4(4'(k)) == c) return 4'(k);
    return 4'hX;
  endfunction
  function automatic logic [7:0] vid_dec(input logic [9:0] c);
    logic [8:0] q;
    logic [7:0] d;
    q = {c[8], c[9] ? ~c[7:0] : c[7:0]};
    d[0] = q[0];
    for (int i = 1; i < 8; i++) d[i] = q[8] ? (q[i] ^ q[i-1]) : ~(q[i] ^ q[i-1]);
    return d;
  endfunction
  function automatic int popc(input logic [7:0] v);
    int n = 0;
    for (int i = 0; i < 8; i++) n += int'(v[i]);
    return n;
  endfunction
  // Figure 5-7: returns {new cnt (32 bit), code (10 bit)}
  function automatic logic [41:0] enc(input logic [7:0] d, input int cnt);
    logic [8:0] qm;
    int n1, n1q, n0q, nc;
    logic [9:0] o;
    n1 = popc(d);
    qm[0] = d[0];
    for (int i = 1; i < 8; i++) qm[i] = ((n1 > 4) || (n1 == 4 && !d[0])) ? ~(qm[i-1] ^ d[i]) : (qm[i-1] ^ d[i]);
    qm[8] = !((n1 > 4) || (n1 == 4 && !d[0]));
    n1q = popc(qm[7:0]);
    n0q = 8 - n1q;
    if (cnt == 0 || n1q == 4) begin
      if (!qm[8]) begin o = {1'b1, 1'b0, ~qm[7:0]}; nc = cnt + n0q - n1q; end
      else        begin o = {1'b0, 1'b1,  qm[7:0]}; nc = cnt + n1q - n0q; end
    end else if ((cnt > 0 && n1q > n0q) || (cnt < 0 && n0q > n1q)) begin
      o = {1'b1, qm[8], ~qm[7:0]};
      nc = cnt + 2 * int'(qm[8]) + n0q - n1q;
    end else begin
      o = {1'b0, qm[8], qm[7:0]};
      nc = cnt - 2 * int'(!qm[8]) + n1q - n0q;
    end
    return {nc[31:0], o};
  endfunction

  // ---- LFSR (6.1.2.2): G(x) = 1 + x^11 + x^12 + x^13 + x^16, eight states per character; the three seeds of Table 6-10
  function automatic logic [15:0] lfsr1(input logic [15:0] s);
    return {s[14:0], 1'b0} ^ (s[15] ? 16'h3801 : 16'h0000);
  endfunction
  function automatic logic [15:0] lfsr8(input logic [15:0] s);
    logic [15:0] r = s;
    for (int i = 0; i < 8; i++) r = lfsr1(r);
    return r;
  endfunction
  function automatic logic [7:0] mask8(input logic [15:0] s);   // SD[k] = D[k] ^ LQ[15-k] (Table 6-11)
    logic [7:0] m;
    for (int k = 0; k < 8; k++) m[k] = s[15 - k];
    return m;
  endfunction
  function automatic logic [3:0] mask4(input logic [15:0] s);
    return {s[12], s[13], s[14], s[15]};
  endfunction
  function automatic logic [3:0] maskcv(input logic [15:0] s);  // SCV[k+1] = controlVector[k] ^ LQ[14-k] (Table 6-16)
    logic [3:0] m;
    for (int k = 0; k < 4; k++) m[k] = s[14 - k];
    return m;
  endfunction
  function automatic logic [15:0] seed(input int ch);
    return 16'hFFFF - 16'(ch);
  endfunction

  // Table 6-10 self check: the first 32 states of channel 0 / 1 / 2 as printed in the specification
  localparam logic [511:0] T610_0 = {16'hFFFF,16'h77EB,16'h4B7C,16'hA445,16'hDDBD,16'hEDCE,16'hFEFA,16'h4AEA,16'h0A44,16'hCC0B,16'hABDC,16'h14B3,16'h9B17,16'hBF87,16'h67A4,16'hCC6F,
                                             16'hCFDC,16'h34DF,16'h5F30,16'hC052,16'hEAD1,16'h49FD,16'h5547,16'h3F59,16'h693A,16'h3A60,16'h883F,16'h1797,16'hF714,16'h64E2,16'hC26C,16'hA4D3};
  localparam logic [511:0] T610_1 = {16'hFFFE,16'h76EB,16'h737D,16'h3D78,16'h3838,16'hA03D,16'h45B9,16'h094A,16'h8A08,16'h5095,16'h355C,16'hE431,16'hC1F2,16'h72D0,16'hA879,16'hF9B0,
                                             16'hA8ED,16'h6DB0,16'h5064,16'hC45C,16'h04D5,16'h3504,16'hBC31,16'h99A7,16'h7F85,16'hDD75,16'h25CE,16'hBE22,16'hFAA5,16'hF5EE,16'hEEE0,16'h98F9};
  localparam logic [511:0] T610_2 = {16'hFFFD,16'h75EB,16'h3B7E,16'hAE3E,16'h2EB6,16'h7628,16'hB07D,16'hCDAA,16'h32DD,16'hCD36,16'hAEDD,16'hCDB6,16'h2EDD,16'h1D28,16'hC01F,16'hA7D1,
                                             16'h01BE,16'h8601,16'h4198,16'hC84E,16'h0ED8,16'hB00F,16'hBFAA,16'h4AA4,16'h4444,16'hCC4B,16'hEBDC,16'h7CFC,16'hEC76,16'h7EFB,16'h9B74,16'hDC87};
  integer table_bad = 0;
  initial begin
    logic [15:0] a, b, c;
    a = seed(0); b = seed(1); c = seed(2);
    for (int i = 0; i < 32; i++) begin
      if (a !== T610_0[(31-i)*16 +: 16] || b !== T610_1[(31-i)*16 +: 16] || c !== T610_2[(31-i)*16 +: 16]) table_bad++;
      a = lfsr8(a); b = lfsr8(b); c = lfsr8(c);
    end
    if (table_bad != 0) $display("HDMI SCR FAIL: the LFSR does not reproduce Table 6-10 (%0d rows differ)", table_bad);
  end

  // ---- the delay line
  logic [9:0] d0 [0:DEPTH-1];
  logic [9:0] d1 [0:DEPTH-1];
  logic [9:0] d2 [0:DEPTH-1];

  logic [15:0] lf [0:2];
  int          cnt [0:2];            // encoder disparity of the video / guard characters (Cnt, Figure 5-7)
  int          sc  [0:2];            // ScrmblrCnt of Table 6-15
  logic        active;               // scrambling is on the wire (an SSCP has been sent)
  int          sscp_left;            // characters of the running SSCP still to send
  logic        prev_ctl;
  logic        prev_vs_act;
  int          gleft;                // leading guard band characters still to come after the first one
  logic [1:0]  st;                   // 0 control, 1 video, 2 island
  int          field;
  logic        done_fault;
  logic        was_video_guard;
  int          vid_n;

  function automatic logic vs_act(input logic [9:0] c0);
    logic [1:0] d;
    d = ctl_dec(c0);
    return VPOL == 0 ? !d[1] : d[1];
  endfunction

  logic [9:0] c0, c1, c2;           // the character being processed
  logic [9:0] r0, r1, r2;
  logic [41:0] e;
  logic [7:0] dv;
  logic [3:0] nib;
  logic [3:0] cv;
  logic [4:0] scv;
  logic itog;
  logic kind_ctl, kind_gb, kind_vid, kind_gbt, kind_term;
  logic sscp_start;
  logic [9:0] scv_code [0:31];
  initial begin
    scv_code[0]  = 10'b0000010111; scv_code[1]  = 10'b1111101000; scv_code[2]  = 10'b0000011011; scv_code[3]  = 10'b1111100100;
    scv_code[4]  = 10'b0000011101; scv_code[5]  = 10'b1111100010; scv_code[6]  = 10'b0000011110; scv_code[7]  = 10'b1111100001;
    scv_code[8]  = 10'b0000100111; scv_code[9]  = 10'b1111011000; scv_code[10] = 10'b0000110011; scv_code[11] = 10'b1111001100;
    scv_code[12] = 10'b0000111001; scv_code[13] = 10'b1111000110; scv_code[14] = 10'b0000111100; scv_code[15] = 10'b1111000011;
    scv_code[16] = 10'b0001000111; scv_code[17] = 10'b1110111000; scv_code[18] = 10'b0001100011; scv_code[19] = 10'b1110011100;
    scv_code[20] = 10'b0001110001; scv_code[21] = 10'b1110001110; scv_code[22] = 10'b0001111000; scv_code[23] = 10'b1110000111;
    scv_code[24] = 10'b0010000111; scv_code[25] = 10'b1101111000; scv_code[26] = 10'b0011000011; scv_code[27] = 10'b1100111100;
    scv_code[28] = 10'b0011100001; scv_code[29] = 10'b1100011110; scv_code[30] = 10'b0011110000; scv_code[31] = 10'b1100001111;
  end

  function automatic logic all_ctl(input int n);
    for (int k = 0; k < n; k++) if (!(is_ctl(d0[k]) && is_ctl(d1[k]) && is_ctl(d2[k])) || !vs_act(d0[k])) return 1'b0;
    return 1'b1;
  endfunction

  always_ff @(posedge clk) begin
    if (!rst_n) begin
      for (int k = 0; k < DEPTH; k++) begin d0[k] <= 10'b1101010100; d1[k] <= 10'b1101010100; d2[k] <= 10'b1101010100; end
      for (int ch = 0; ch < 3; ch++) begin lf[ch] <= seed(ch); cnt[ch] <= 0; sc[ch] <= 0; end
      active <= 1'b0; sscp_left <= 0; sscps <= 32'd0; prev_ctl <= 1'b1; prev_vs_act <= 1'b0; gleft <= 0; st <= 2'd0; field <= 0; done_fault <= 1'b0;
      o0 <= 10'b1101010100; o1 <= 10'b1101010100; o2 <= 10'b1101010100; scrambling <= 1'b0; vid_n <= 0;
    end else begin
      for (int k = 0; k < DEPTH - 1; k++) begin d0[k] <= d0[k+1]; d1[k] <= d1[k+1]; d2[k] <= d2[k+1]; end
      d0[DEPTH-1] <= i0; d1[DEPTH-1] <= i1; d2[DEPTH-1] <= i2;
      c0 = d0[0]; c1 = d1[0]; c2 = d2[0];
      r0 = c0; r1 = c1; r2 = c2;
      kind_ctl = is_ctl(c0) && is_ctl(c1) && is_ctl(c2);
      kind_gb = 1'b0; kind_vid = 1'b0; kind_gbt = 1'b0; kind_term = 1'b0;
      // ---- classify
      if (kind_ctl) begin
        st <= 2'd0; gleft <= 0;
      end else if (st == 2'd0) begin
        kind_gb = 1'b1;
        was_video_guard = (c2 == 10'b1011001100);
        st <= was_video_guard ? 2'd1 : 2'd2;
        gleft <= 1;
        vid_n <= 0;
      end else if (gleft > 0) begin
        kind_gb = 1'b1;
        gleft <= gleft - 1;
      end else if (st == 2'd1) begin
        kind_vid = 1'b1;
        vid_n <= vid_n + 1;
      end else begin
        // island data or trailing guard: the next control character ends the island two characters after the first trailing guard
        if ((!(is_ctl(d0[1]) && is_ctl(d1[1]) && is_ctl(d2[1])) && (is_ctl(d0[2]) && is_ctl(d1[2]) && is_ctl(d2[2]))) || (is_ctl(d0[1]) && is_ctl(d1[1]) && is_ctl(d2[1]))) kind_gbt = 1'b1;
        else kind_term = 1'b1;
      end
      // ---- SSCP
      sscp_start = 1'b0;
      if (kind_ctl && en && sscp_left == 0 && vs_act(c0) && !prev_vs_act && all_ctl(8) && !(fault == 8'd6 && field >= 1)) begin
        sscp_start = 1'b1;
        sscp_left = (fault == 8'd4 && field >= 1 && !done_fault) ? 7 : 8;
        if (fault == 8'd4 && field >= 1) done_fault <= 1'b1;
      end
      if (kind_ctl) begin
        prev_vs_act <= vs_act(c0);
        if (vs_act(c0) && !prev_vs_act) field <= field + 1;
      end
      if (sscp_left > 0) begin
        // unscrambled control characters; the LFSRs are loaded with the seeds for the first character after the run
        sscp_left = sscp_left - 1;
        if (sscp_left == 0) begin
          for (int ch = 0; ch < 3; ch++) begin lf[ch] <= seed(ch); cnt[ch] <= 0; sc[ch] <= 0; end
          active <= 1'b1;
          scrambling <= 1'b1;
          sscps <= sscps + 32'd1;
        end
      end else if (active && en) begin
        // ---- scrambled character
        logic [15:0] l [0:2];
        logic [9:0] cin [0:2];
        logic [9:0] out [0:2];
        l[0] = lf[0]; l[1] = lf[1]; l[2] = lf[2];
        cin[0] = c0; cin[1] = c1; cin[2] = c2;
        for (int ch = 0; ch < 3; ch++) begin
          if (kind_ctl) begin
            cv = {ctl_dec(cin[ch]), 2'(ch)};
            // IToggle (Table 6-15)
            if (sc[ch] == 2) begin itog = 1'b0; sc[ch] <= 0; end
            else if (sc[ch] == -2) begin itog = 1'b1; sc[ch] <= 0; end
            else begin itog = l[ch][15]; sc[ch] <= l[ch][15] ? 2 : -2; end
            scv = {cv ^ maskcv(l[ch]), itog};
            out[ch] = scv_code[scv];
            cnt[ch] <= 0;
          end else if (kind_gb) begin
            if (st == 2'd1 || (st == 2'd0 && c2 == 10'b1011001100)) begin
              // video guard band (Table 6-13): 0xAB, 0x55, 0xAB, scrambled then TMDS encoded
              dv = (ch == 1 ? 8'h55 : 8'hAB) ^ mask8(l[ch]);
              e = enc(dv, cnt[ch]); out[ch] = e[9:0]; cnt[ch] <= int'(e[41:10]);
            end else if (ch == 0) begin
              nib = terc4_dec(cin[0]) ^ mask4(l[0]);
              out[ch] = terc4(nib);
            end else begin
              dv = 8'h55 ^ mask8(l[ch]);                    // Table 6-14
              e = enc(dv, cnt[ch]); out[ch] = e[9:0]; cnt[ch] <= int'(e[41:10]);
            end
          end else if (kind_vid) begin
            dv = vid_dec(cin[ch]) ^ mask8(l[ch]);
            e = enc(dv, cnt[ch]);
            out[ch] = e[9:0]; cnt[ch] <= int'(e[41:10]);
            if (fault == 8'd9 && field >= 2 && !done_fault && vid_n == 6 && ch == 1 && cnt[ch] != 0) begin
              e = enc(dv, -cnt[ch]);
              if (e[9:0] != out[ch]) begin out[ch] = e[9:0]; done_fault <= 1'b1; end
            end
          end else if (kind_gbt) begin
            if (ch == 0) begin nib = terc4_dec(cin[0]) ^ mask4(l[0]); out[ch] = terc4(nib); end
            else begin dv = 8'h55 ^ mask8(l[ch]); e = enc(dv, cnt[ch]); out[ch] = e[9:0]; cnt[ch] <= int'(e[41:10]); end
          end else begin
            nib = terc4_dec(cin[ch]) ^ mask4(l[ch]);
            out[ch] = terc4(nib);
          end
        end
        // fault injection (second field on, once)
        if (field >= 2 && !done_fault && kind_ctl && prev_ctl && !sscp_start) begin
          if (fault == 8'd5)  begin out[1] = ctl_enc(2'b00); done_fault <= 1'b1; end
          if (fault == 8'd7)  begin logic [9:0] tmp; tmp = out[1]; out[1] = out[2]; out[2] = tmp; done_fault <= 1'b1; end
          if (fault == 8'd8)  begin out[0] = ~out[0]; done_fault <= 1'b1; end
        end
        if (fault == 8'd10 && field >= 2 && !done_fault && kind_gb && st == 2'd0 && c2 == 10'b1011001100) begin
          out[0] = c0; out[1] = c1; out[2] = c2; done_fault <= 1'b1;
        end
        r0 = out[0]; r1 = out[1]; r2 = out[2];
        for (int ch = 0; ch < 3; ch++) lf[ch] <= lfsr8(lf[ch]);
      end
      prev_ctl <= kind_ctl;
      o0 <= r0; o1 <= r1; o2 <= r2;
    end
  end
endmodule
