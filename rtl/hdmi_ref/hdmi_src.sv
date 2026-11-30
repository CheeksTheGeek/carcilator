// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// hdmi_src: an HDMI 1.4 / DVI 1.0 transmitter at the TMDS-character level (HDMI 1.4 sections 5.2, 5.3, 5.4, 7, 8.2): it outputs, per TMDS clock, the three 10-bit
// characters q_out[9:0] of channels 0 (B, HSYNC / VSYNC), 1 (G) and 2 (R) of a raster of 8 bit RGB pixels (24 bit colour, optional pixel repetition), with control periods and
// preambles, video guard bands, data islands (BCH parity, TERC4) holding the AVI InfoFrame (every frame), an optional General Control packet, the Audio InfoFrame, Audio Clock
// Regeneration packets and Audio Sample packets (2 channel L-PCM, layout 0). The TMDS serialiser and the HDCP engine are out of scope (HDCP 1.4 would attach to the
// video data periods: an ENC_EN window, 5.2.1, is not generated).
//
// The layout of the stream is that of the Rust model hdmi::source::Source (crates/hdmi/src/source.rs: "defined here"): each line is HACT active pixels then HFP + HSW + HBP
// blanking characters, a data island starts 4 characters into each blanking segment, the InfoFrames go into the first island of the VSYNC line. The first line after reset
// follows the prologue of that model (12 control characters, preamble, guard band). The pixel pattern and the audio words are those of hdmi::source::default_pixel / default_sample.
//
//   hdmi_en   1: HDMI (guard bands, islands); 0: DVI (control characters only in blanking). Held constant while rst_n is high.
//   fault     fault injection (simulation only, +FAULT=n of the testbench): 0 none; the numbers are listed in tb_hdmi.sv with the rule each is meant to break.
`timescale 1ps/1ps

module hdmi_src #(
  parameter int HACT = 32, parameter int HFP = 16, parameter int HSW = 16, parameter int HBP = 48,
  parameter int VACT = 8,  parameter int VFP = 2,  parameter int VSW = 2,  parameter int VBP = 4,
  parameter int HPOL = 0,  parameter int VPOL = 0,
  parameter int PR = 0,                  // pixel repetition: every pixel is sent PR + 1 times (the AVI InfoFrame says so)
  parameter int VIC = 0,
  parameter int FS = 0,                  // audio sample rate in Hz (0: no audio): 32000, 44100, 48000, 96000
  parameter longint TMDS_HZ = 25000000,
  parameter int NOM_N = 6144,            // ACR N (7.2.1: 128 fs / 1500 <= N <= 128 fs / 300)
  parameter int GCP = 0                  // 1: a General Control packet (CD = 4, 24 bit colour) in every frame
) (
  input  logic       clk,
  input  logic       rst_n,
  input  logic       hdmi_en,
  input  logic [7:0] fault,
  output logic [9:0] ch0,
  output logic [9:0] ch1,
  output logic [9:0] ch2
);
  localparam int HT = HACT + HFP + HSW + HBP;
  localparam int VT = VACT + VFP + VSW + VBP;
  localparam int VSL = VACT + VFP;        // the VSYNC line: the frame's InfoFrames go into its first island
  localparam longint CTSV = (FS == 0) ? 0 : (TMDS_HZ * NOM_N) / (128 * FS);

  // ---------------------------------------------------------------- character tables
  function automatic logic [9:0] ctl_char(input logic d1, input logic d0);   // 5.4.2
    case ({d1, d0})
      2'b00: ctl_char = 10'b1101010100;
      2'b01: ctl_char = 10'b0010101011;
      2'b10: ctl_char = 10'b0101010100;
      default: ctl_char = 10'b1010101011;
    endcase
  endfunction

  function automatic logic [9:0] terc4(input logic [3:0] d);                 // 5.4.3
    case (d)
      4'h0: terc4 = 10'b1010011100;
      4'h1: terc4 = 10'b1001100011;
      4'h2: terc4 = 10'b1011100100;
      4'h3: terc4 = 10'b1011100010;
      4'h4: terc4 = 10'b0101110001;
      4'h5: terc4 = 10'b0100011110;
      4'h6: terc4 = 10'b0110001110;
      4'h7: terc4 = 10'b0100111100;
      4'h8: terc4 = 10'b1011001100;
      4'h9: terc4 = 10'b0100111001;
      4'hA: terc4 = 10'b0110011100;
      4'hB: terc4 = 10'b1011000110;
      4'hC: terc4 = 10'b1010001110;
      4'hD: terc4 = 10'b1001110001;
      4'hE: terc4 = 10'b0101100011;
      default: terc4 = 10'b1011000011;
    endcase
  endfunction

  localparam logic [9:0] VGUARD0 = 10'b1011001100;   // Table 5-5 (channels 0 and 2); channel 1: 0100110011
  localparam logic [9:0] VGUARD1 = 10'b0100110011;
  localparam logic [9:0] IGUARD  = 10'b0100110011;   // Table 5-6, channels 1 and 2

  // the video encoder of Figure 5-7: returns {cnt_out[31:0], q_out[9:0]}
  function automatic logic [41:0] enc(input logic [7:0] d, input integer cnt);
    integer n1d, n1, n0, i, c;
    logic xnor_sel;
    logic [8:0] qm;
    logic q8;
    logic [7:0] lo;
    logic [9:0] q;
    n1d = 0;
    for (i = 0; i < 8; i++) n1d += d[i];
    xnor_sel = (n1d > 4) || (n1d == 4 && !d[0]);
    qm[0] = d[0];
    for (i = 1; i < 8; i++) qm[i] = xnor_sel ? ~(qm[i-1] ^ d[i]) : (qm[i-1] ^ d[i]);
    qm[8] = ~xnor_sel;
    q8 = qm[8];
    lo = qm[7:0];
    n1 = 0;
    for (i = 0; i < 8; i++) n1 += lo[i];
    n0 = 8 - n1;
    c = cnt;
    if (cnt == 0 || n1 == n0) begin
      q = {~q8, q8, q8 ? lo : ~lo};
      c = c + (q8 ? (n1 - n0) : (n0 - n1));
    end else if ((cnt > 0 && n1 > n0) || (cnt < 0 && n0 > n1)) begin
      q = {1'b1, q8, ~lo};
      c = c + 2 * (q8 ? 1 : 0) + (n0 - n1);
    end else begin
      q = {1'b0, q8, lo};
      c = c - 2 * (q8 ? 0 : 1) + (n1 - n0);
    end
    enc = {c[31:0], q};
  endfunction

  // BCH parity of 3 (header) or 7 (subpacket) bytes, 5.2.3.5: x^8 + x^7 + x^6 + 1, data LSB first, byte 0 first
  function automatic logic [7:0] bch(input logic [55:0] data, input integer nbytes);
    logic [7:0] e;
    logic fb;
    integer b, i;
    e = 8'h00;
    for (b = 0; b < nbytes; b++)
      for (i = 0; i < 8; i++) begin
        fb = e[0] ^ data[8*b+i];
        e = {1'b0, e[7:1]} ^ (fb ? 8'h83 : 8'h00);
      end
    bch = e;
  endfunction

  function automatic logic [3:0] fs_code(input int f);                       // Table 7-4, bits 24..27 as {b27, b26, b25, b24}
    case (f)
      32000: fs_code = 4'b0011;
      44100: fs_code = 4'b0000;
      48000: fs_code = 4'b0010;
      96000: fs_code = 4'b1010;
      default: fs_code = 4'b0000;
    endcase
  endfunction

  function automatic logic ev_par(input logic [23:0] s, input logic v, input logic u, input logic c);
    ev_par = (^s) ^ v ^ u ^ c;
  endfunction

  function automatic logic hs_lvl(input int xx);
    logic a;
    a = (xx >= HACT + HFP) && (xx < HACT + HFP + HSW);
    hs_lvl = a ? (HPOL != 0) : (HPOL == 0);
  endfunction
  function automatic logic vs_lvl(input int yy);
    logic a;
    a = (yy >= VACT + VFP) && (yy < VACT + VFP + VSW);
    vs_lvl = a ? (VPOL != 0) : (VPOL == 0);
  endfunction

  // ---------------------------------------------------------------- state
  int x, y;
  logic [31:0] frame;
  integer ec0, ec1, ec2;
  longint acc;
  int pend;
  longint aidx;
  longint acr_t;
  logic acr_pend;
  logic f_avi, f_aif, f_gcp, f_null;      // frame packets still to send on the VSYNC line
  int isl_np;                             // packets in the island being sent
  logic [31:0] pkhdr [0:7];
  logic [63:0] pkblk [0:31];

  localparam int ISLC_N = 4;

  task automatic put(input int s, input logic [23:0] hb, input logic [223:0] body, input logic [7:0] hxor, input logic [7:0] sxor);
    int j;
    pkhdr[s] = {bch({32'h0, hb}, 3) ^ hxor, hb};
    for (j = 0; j < 4; j++)
      pkblk[4*s+j] = {bch(body[56*j+:56], 7) ^ ((j == 2) ? sxor : 8'h00), body[56*j+:56]};
  endtask

  // InfoFrame (5.3.5): header HB0 = ty, HB1 = version, HB2 = length; PB0 the checksum; PB1.. the data bytes
  task automatic build_if(input logic [7:0] ty, input logic [7:0] ver, input int len, input logic [215:0] data, output logic [23:0] hb, output logic [223:0] body);
    int i;
    logic [7:0] sum;
    hb = {len[7:0], ver, ty};
    body = 224'h0;
    sum = ty + ver + len[7:0];
    for (i = 0; i < len; i++) begin
      body[8*(i+1)+:8] = data[8*i+:8];
      sum = sum + data[8*i+:8];
    end
    body[7:0] = 8'h00 - sum;
  endtask

  // choose and build the packets of the island that starts now (the frame packets on the VSYNC line, then ACR, then audio samples)
  task automatic plan_island(input int seg_len, input logic vtail, input logic is_vsl);
    int cap, s, j, n, k, after;
    logic stop, built;
    logic [23:0] hb;
    logic [223:0] body;
    logic [215:0] dd;
    logic [31:0] fi, cts_use;
    logic [3:0] cs_code, present, bb;
    logic [23:0] l, r;
    logic [7:0] fl;
    logic cb, pl, pr_;
    after = vtail ? 30 : 16;
    cap = (seg_len >= after) ? (seg_len - after) / 32 : 0;
    if (cap > 7) cap = 7;
    isl_np = 0;
    stop = 1'b0;
    for (s = 0; s < cap; s++) begin
      built = 1'b1;
      if (stop) begin
        built = 1'b0;
      end else if (is_vsl && f_gcp) begin
        f_gcp = 1'b0;
        hb = 24'h000003;
        body = 224'h0;
        for (j = 0; j < 4; j++) body[56*j+8+:8] = 8'h04;      // CD = 4 (24 bit), PP = 0
        put(s, hb, body, 8'h0, 8'h0);
      end else if (is_vsl && f_avi) begin
        f_avi = 1'b0;
        dd = 216'h0;
        dd[24+:8] = VIC[7:0];
        dd[32+:8] = (fault == 8'd15) ? 8'h01 : PR[7:0];
        build_if(8'h82, 8'h02, (fault == 8'd4) ? 12 : 13, dd, hb, body);
        put(s, hb, body, 8'h0, 8'h0);
      end else if (is_vsl && f_aif) begin
        f_aif = 1'b0;
        dd = 216'h0;
        dd[0+:8] = 8'h01;                                       // CC = 1: 2 channels
        build_if(8'h84, (fault == 8'd12) ? 8'h02 : 8'h01, 10, dd, hb, body);
        put(s, hb, body, 8'h0, 8'h0);
      end else if (is_vsl && f_null) begin
        f_null = 1'b0;
        if (fault == 8'd3) begin
          // a Source Product Description InfoFrame (0x83, length 25) with a wrong checksum
          dd = 216'h0;
          dd[0+:8] = "C";
          build_if(8'h83, 8'h01, 25, dd, hb, body);
          body[7:0] = body[7:0] + 8'h01;
        end else begin
          hb = 24'h000000;                    // a Null packet with a non-zero byte
          body = 224'h0;
          body[7:0] = 8'h01;
        end
        put(s, hb, body, 8'h0, 8'h0);
      end else if (acr_pend) begin
        acr_pend = 1'b0;
        hb = (fault == 8'd9) ? 24'h000101 : 24'h000001;
        body = 224'h0;
        cts_use = (fault == 8'd6) ? 32'd12207 : (fault == 8'd7) ? (CTSV[31:0] + 32'd100) : CTSV[31:0];
        fi = (fault == 8'd6) ? 32'd3000 : NOM_N;
        for (j = 0; j < 4; j++) begin
          body[56*j+8+:8]  = {4'h0, cts_use[19:16]};
          body[56*j+16+:8] = cts_use[15:8];
          body[56*j+24+:8] = cts_use[7:0];
          body[56*j+32+:8] = {4'h0, fi[19:16]};
          body[56*j+40+:8] = fi[15:8];
          body[56*j+48+:8] = fi[7:0];
        end
        put(s, hb, body, 8'h0, 8'h0);
      end else if (pend > 0) begin
        n = (pend < 4) ? pend : 4;
        body = 224'h0;
        present = 4'h0;
        bb = 4'h0;
        cs_code = (fault == 8'd8) ? 4'b0000 : fs_code(FS);
        for (j = 0; j < n; j++) begin
          k = int'((aidx + j) % 192);
          l = 24'(((aidx + j) * 64'h9E37) ^ 64'h123456);
          r = 24'(((aidx + j) * 64'h51ED) ^ 64'hABCDEF);
          cb = (k >= 24 && k < 28) ? cs_code[k-24] : 1'b0;
          pl = ev_par(l, 1'b0, 1'b0, cb);
          pr_ = ev_par(r, 1'b0, 1'b0, cb);
          if (fault == 8'd5 && j == 0) pl = ~pl;
          fl = {pr_, cb, 1'b0, 1'b0, pl, cb, 1'b0, 1'b0};
          body[56*j+:56] = {fl, r, l};
          present[j] = 1'b1;
          if (k == 0) bb[j] = 1'b1;
        end
        pend = pend - n;
        aidx = aidx + n;
        hb = {bb, 4'h0, 4'h0, present, 8'h02};
        put(s, hb, body, (fault == 8'd1) ? 8'h01 : 8'h00, (fault == 8'd2) ? 8'h80 : 8'h00);
      end else begin
        built = 1'b0;
        stop = 1'b1;
      end
      if (built) isl_np = isl_np + 1;
    end
  endtask

  int c, seg_len, n_, k_, slot, islc, xr;
  logic hs, vs, active_line, in_video, next_active, vtail, is_vsl;
  logic [7:0] pxr, pxg, pxb;
  logic [41:0] e0, e1, e2;
  logic [31:0] hd;
  logic [63:0] bl0, bl1, bl2, bl3;
  logic [9:0] o0, o1, o2;

  always @(posedge clk) begin
    if (!rst_n) begin
      x <= HT - (hdmi_en ? 22 : 12);
      y <= VT - 1;
      frame <= 32'hFFFFFFFF;
      ec0 = 0; ec1 = 0; ec2 = 0;
      acc = 0; pend = 0; aidx = 0; acr_t = 0; acr_pend = (FS != 0);
      f_avi = 1'b0; f_aif = 1'b0; f_gcp = 1'b0; f_null = 1'b0;
      isl_np = 0;
      ch0 <= ctl_char(vs_lvl(VT - 1), hs_lvl(0));
      ch1 <= ctl_char(1'b0, 1'b0);
      ch2 <= ctl_char(1'b0, 1'b0);
    end else begin
      hs = hs_lvl(x);
      vs = vs_lvl(y);
      active_line = (y < VACT);
      in_video = active_line && (x < HACT);
      next_active = (y == VT - 1) ? (VACT > 0) : (y + 1 < VACT);
      vtail = hdmi_en && next_active;
      is_vsl = (y == VSL);
      // audio sample arrival and the ACR timer
      if (FS != 0 && hdmi_en) begin
        acc = acc + FS;
        if (acc >= TMDS_HZ) begin
          acc = acc - TMDS_HZ;
          pend = pend + 1;
        end
        acr_t = acr_t + 1;
        if (acr_t >= ((fault == 8'd6) ? 64'd12207 : CTSV)) begin
          acr_t = 0;
          acr_pend = 1'b1;
        end
      end
      if (x == 0 && is_vsl && hdmi_en) begin
        f_avi = (fault != 8'd13);
        f_aif = (FS != 0) && (fault != 8'd14);
        f_gcp = (GCP != 0);
        f_null = (fault == 8'd10) || (fault == 8'd3);
      end
      // default: control characters carrying HSYNC / VSYNC
      o0 = ctl_char(vs, hs);
      o1 = ctl_char(1'b0, 1'b0);
      o2 = ctl_char(1'b0, 1'b0);
      if (in_video) begin
        if (x == 0) begin ec0 = 0; ec1 = 0; ec2 = 0; end
        xr = x / (PR + 1);
        pxb = 8'((xr * 7) ^ (y * 13) ^ int'(frame));
        pxg = 8'(xr + y * 5 + int'(frame) * 3);
        pxr = 8'(xr ^ (y << 3) ^ (int'(frame) << 5));
        e0 = enc(pxb, ec0); ec0 = int'(e0[41:10]); o0 = e0[9:0];
        e1 = enc(pxg, ec1); ec1 = int'(e1[41:10]); o1 = e1[9:0];
        e2 = enc(pxr, ec2); ec2 = int'(e2[41:10]); o2 = e2[9:0];
      end else begin
        c = active_line ? (x - HACT) : x;
        seg_len = active_line ? (HT - HACT) : HT;
        islc = (fault == 8'd17 && active_line) ? 24 : ISLC_N;
        if (hdmi_en && c == islc) plan_island(seg_len, vtail, is_vsl);
        if (hdmi_en && isl_np > 0 && c >= islc && c < islc + 12 + 32 * isl_np) begin
          n_ = c - islc;
          if (n_ < 8) begin
            if (!(fault == 8'd18 && n_ == 0)) begin
              o1 = ctl_char(1'b0, 1'b1);       // CTL0..CTL3 = 1010 (data island preamble)
              o2 = ctl_char(1'b0, 1'b1);
            end
          end else if (n_ < 10) begin
            o0 = terc4({2'b11, vs, hs});
            o1 = IGUARD;
            o2 = IGUARD;
          end else if (n_ < 10 + 32 * isl_np) begin
            k_ = (n_ - 10) % 32;
            slot = (n_ - 10) / 32;
            hd = pkhdr[slot];
            bl0 = pkblk[4*slot]; bl1 = pkblk[4*slot+1]; bl2 = pkblk[4*slot+2]; bl3 = pkblk[4*slot+3];
            o0 = terc4({(k_ == 0), hd[k_], vs, hs});
            o1 = terc4({bl3[2*k_], bl2[2*k_], bl1[2*k_], bl0[2*k_]});
            o2 = terc4({bl3[2*k_+1], bl2[2*k_+1], bl1[2*k_+1], bl0[2*k_+1]});
          end else if (!(fault == 8'd19 && n_ == 11 + 32 * isl_np)) begin
            o0 = terc4({2'b11, vs, hs});
            o1 = IGUARD;
            o2 = IGUARD;
          end
        end else if (vtail && c >= seg_len - 10) begin
          if (c < seg_len - 2) begin
            o1 = ctl_char(1'b0, 1'b1);         // CTL0..CTL3 = 1000 (video data preamble)
            o2 = ctl_char(1'b0, 1'b0);
          end else if (!(fault == 8'd20 && c == seg_len - 1)) begin
            o0 = VGUARD0;
            o1 = VGUARD1;
            o2 = VGUARD0;
          end
        end
        if (fault == 8'd16 && active_line && y == 3 && c == 60) o1 = 10'h000;   // none of the control characters, in the middle of a control period
      end
      ch0 <= o0;
      ch1 <= o1;
      ch2 <= o2;
      if (x == HT - 1) begin
        x <= 0;
        if (y == VT - 1) begin
          y <= 0;
          frame <= frame + 1;
        end else y <= y + 1;
      end else x <= x + 1;
    end
  end
endmodule
