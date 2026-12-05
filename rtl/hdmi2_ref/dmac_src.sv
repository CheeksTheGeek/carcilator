// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Reference eARC TX audio source (Differential Mode Audio Channel, HDMI 2.1 section 9.5.2), written from the specification text, independently of the Rust models: IEC 60958
// sub-frames (preamble B / M / W, 24 audio bits, V, U, C, parity), biphase-mark coding of time slots 4 .. 31, channel status of Tables 9-23 .. 9-28, the IEC 61937 error
// correction of Figure 9-19, the U-bit messages of Table 9-29 and the falling-edge modulation of Figures 9-12 / 9-13: every biphase-mark cell starts with a rising edge, the
// falling edge follows 0.4 T (cell 0) or 0.6 T (cell 1) later. Behavioural, time driven (`#` delays), T = 100 ns by default.
//   SCEN 0: two blocks of stereo L-PCM, 1: format change (two muted blocks, 100 ms silence, a different format), 2: IEC 61937 with ECC, 3: an ACP U-bit message
//   `fault` (0 = none): see the table at the end of the file. All data depend on `seed` (+SEED=n).
`timescale 1ps/1ps

module dmac_src #(parameter longint T = 100000) (
  input  integer      scen,
  input  logic [31:0] seed,
  input  logic [7:0]  fault,
  output logic        dm,
  output logic        done
);
  reg [31:0] rnd;
  reg lv;                 // level of the last cell
  integer fall_adj;
  integer cellno, sfno;
  reg cs [0:191];
  reg ub [0:511];
  integer nu;
  reg duty_done;
  longint period_now;

  function automatic [31:0] nxt(input [31:0] x);
    reg [31:0] y;
    begin y = x ^ (x << 13); y = y ^ (y >> 17); y = y ^ (y << 5); nxt = y; end
  endfunction

  // one biphase-mark cell as a falling-edge-modulated pulse
  task automatic emit_cell(input c);
    longint p, f;
    begin
      p = T;
      if (fault == 8'd39) p = T + T / 500;                      // 0.2 % slow: more than 1000 ppm
      if (fault == 8'd38 && cellno == 300) p = 10000;            // shorter than 1 / 98.304 MHz
      if (fault == 8'd38 && cellno == 301) p = T + 90000;        // the next cell makes up for it: the 64 cell average stays in range
      f = c ? (p * 60 / 100) : (p * 40 / 100);
      if (fault == 8'd40 && cellno >= 400 && !c && !duty_done) begin f = p * 34 / 100; duty_done = 1'b1; end
      dm = 1'b1; #(f); dm = 1'b0; #(p - f);
      cellno = cellno + 1;
      lv = c;
    end
  endtask

  task automatic preamble(input integer kind);   // 0 B, 1 M, 2 W
    reg [7:0] pat; integer i;
    begin
      pat = (kind == 0) ? 8'b11101000 : (kind == 1) ? 8'b11100010 : 8'b11100100;
      if (lv) pat = ~pat;
      for (i = 7; i >= 0; i = i - 1) emit_cell(pat[i]);
    end
  endtask

  // slots 4 .. 31 of one sub-frame: 28 bits, biphase-mark coded
  task automatic body(input [27:0] bits, input integer brk_slot);
    integer i; reg first, second;
    begin
      for (i = 0; i < 28; i = i + 1) begin
        first = (brk_slot == i) ? lv : ~lv;
        second = bits[i] ? ~first : first;
        emit_cell(first); emit_cell(second);
      end
    end
  endtask

  function automatic [27:0] slots(input [23:0] data, input v, input u, input c, input integer bad_par);
    reg [27:0] s;
    begin
      s = 28'd0; s[23:0] = data; s[24] = v; s[25] = u; s[26] = c;
      s[27] = (^s[26:0]);                // even parity over slots 4 .. 31
      if (bad_par != 0) s[27] = ~s[27];
      slots = s;
    end
  endfunction

  task automatic subframe(input integer kind, input [23:0] data, input v, input u, input c, input integer bad_par, input integer brk_slot);
    begin
      preamble(kind);
      body(slots(data, v, u, c, bad_par), brk_slot);
      sfno = sfno + 1;
    end
  endtask

  // channel status: kind 0 stereo L-PCM, 1 multi-channel L-PCM 8 ch, 2 IEC 61937 layout A, 3 multi-channel 16 ch
  task automatic mkcs(input integer kind, input mute);
    integer i;
    begin
      for (i = 0; i < 192; i = i + 1) cs[i] = 1'b0;
      case (kind)
        1: begin cs[5] = 1'b1; cs[44] = 1'b1; cs[45] = 1'b1; cs[46] = 1'b1; cs[47] = 1'b0; end
        2: begin cs[1] = 1'b1; end
        3: begin cs[5] = 1'b1; cs[44] = 1'b1; cs[45] = 1'b1; cs[46] = 1'b0; cs[47] = 1'b1; end
        default: ;
      endcase
      cs[146] = mute;
      if (fault == 8'd44) cs[0] = 1'b1;                              // not a combination of Table 9-23
      if (fault == 8'd45) begin cs[5] = 1'b1; cs[44] = 1'b1; cs[45] = 1'b1; cs[46] = 1'b1; cs[47] = 1'b1; end   // invalid layout
    end
  endtask

  function automatic [7:0] bchsyn(input [15:0] w, input v, input u, input c);
    reg [23:0] x; reg [7:0] r; reg fb; integer i;
    begin
      x = {c, u, v, 5'b00000, w};
      r = 8'h00;
      for (i = 0; i < 24; i = i + 1) begin
        fb = r[0] ^ x[i];
        r = (r >> 1) ^ (fb ? 8'h83 : 8'h00);
      end
      bchsyn = r;
    end
  endfunction

  // one block; `data` words come from the LFSR; mode 0 plain, 1 IEC 61937 with ECC
  task automatic block(input integer mode, input integer ubase);
    integer f, i, k;
    reg [26:0] a, b; reg [26:0] sa, sb2; reg [7:0] s1, s2; reg [15:0] w1, w2; reg [23:0] d1, d2; reg tmp;
    begin
      for (f = 0; f < 192; f = f + 1) begin
        rnd = nxt(rnd);
        if (mode == 0) begin
          d1 = rnd[23:0]; rnd = nxt(rnd); d2 = rnd[23:0];
          subframe((f == 0) ? 0 : 1, d1, 1'b0, ((ubase >= 0) && (ubase + f < nu)) ? ub[ubase + f] : 1'b0, cs[f], (fault == 8'd42 && sfno == 6) ? 1 : 0, (fault == 8'd41 && sfno == 4) ? 10 : -1);
          subframe((fault == 8'd43 && sfno == 5) ? 1 : 2, d2, 1'b0, 1'b0, cs[f], 0, -1);
        end else begin
          w1 = rnd[15:0]; rnd = nxt(rnd); w2 = rnd[15:0];
          s1 = bchsyn(w1, 1'b0, 1'b0, cs[f]); s2 = bchsyn(w2, 1'b0, 1'b0, cs[f]);
          if (fault == 8'd48 && f == 10) s1[1] = ~s1[1];
          a = {cs[f], 1'b0, 1'b0, s1, w1}; b = {cs[f], 1'b0, 1'b0, s2, w2};
          for (i = 0; i < 27; i = i + 2) begin tmp = a[i]; a[i] = b[i]; b[i] = tmp; end   // interleave the even bits
          subframe((f == 0) ? 0 : 1, {a[23:0]}, a[24], a[25], a[26], 0, -1);
          subframe(2, {b[23:0]}, b[24], b[25], b[26], 0, -1);
        end
      end
    end
  endtask

  // an ACP U-bit message of 47 information units: build the bit stream into ub[0 .. nu-1]
  task automatic mk_umsg;
    reg [255:0] body_bits; reg [7:0] crc; reg fb; integer i, n, iu;
    reg [351:0] data; integer cnt;
    begin
      // CH7..CH0 = 0, HB0..HB2 = 04 00 00 (ACP), PB0..PB27: 01 then a seed dependent pattern
      body_bits = 256'd0;
      body_bits[255:248] = 8'h00; body_bits[247:240] = 8'h04; body_bits[239:232] = 8'h00; body_bits[231:224] = 8'h00;
      body_bits[223:216] = 8'h01;
      body_bits[215:208] = seed[7:0];
      crc = 8'hFF;
      for (i = 255; i >= 0; i = i - 1) begin
        fb = crc[7] ^ body_bits[i];
        crc = {crc[6:0], 1'b0} ^ (fb ? 8'h1D : 8'h00);
      end
      if (fault == 8'd49) crc = crc ^ 8'h10;
      // IU 1 .. 3
      n = 0;
      ub[n] = 1'b1; ub[n+1] = 1'b1; ub[n+2] = 1'b1; ub[n+3] = 1'b0; ub[n+4] = 1'b1; ub[n+5] = 1'b1; ub[n+6] = 1'b0; ub[n+7] = 1'b0; n = 8;
      cnt = (fault == 8'd50) ? 44 : 45;
      ub[n] = 1'b1; for (i = 0; i < 7; i = i + 1) ub[n + 1 + i] = cnt[6 - i]; n = 16;
      ub[n] = 1'b1; for (i = 0; i < 7; i = i + 1) ub[n + 1 + i] = 1'b0; n = 24;
      // data bits: CRC7..0 then the 256 body bits
      data = 352'd0;
      for (i = 0; i < 8; i = i + 1) data[351 - i] = crc[7 - i];
      for (i = 0; i < 256; i = i + 1) data[343 - i] = body_bits[255 - i];
      for (iu = 4; iu <= 47; iu = iu + 1) begin
        ub[n] = 1'b1; ub[n + 1] = 1'b0;
        for (i = 0; i < 6; i = i + 1) ub[n + 2 + i] = data[351 - (iu - 4) * 6 - i];
        n = n + 8;
      end
      nu = n;
    end
  endtask

  initial begin
    rnd = (seed ^ 32'h2468_ACE1) | ((seed == 32'h2468_ACE1) ? 32'd1 : 32'd0); lv = 1'b0; dm = 1'b0; done = 1'b0; cellno = 0; sfno = 0; nu = 0; duty_done = 1'b0;
    #(2000000);
    case (scen)
      0: begin mkcs(0, 1'b0); block(0, -1); block(0, -1); end
      1: begin
        mkcs(0, (fault == 8'd46) ? 1'b0 : 1'b1); block(0, -1);
        mkcs(0, 1'b1); block(0, -1);
        lv = 1'b0;
        #((fault == 8'd47) ? 99999999000 : 100000000000);      // silence: the differential signal is held
        mkcs(1, 1'b0); block(0, -1);
      end
      2: begin mkcs(2, 1'b0); block(1, -1); end
      3: begin mk_umsg; mkcs(0, 1'b0); block(0, 0); block(0, 192); end
      default: ;
    endcase
    emit_cell(1'b0);        // closes the last cell
    #(2000000);
    done = 1'b1;
  end
endmodule

// fault table (`fault`): 38 cell period 10 ns (A38)   39 bit rate 0.2 % off (A39)   40 falling edge at 34 % (A40)   41 biphase-mark break (A41)   42 wrong parity (A42)
//  43 wrong preamble (A43)   44 channel status combination (A44)   45 channel status layout (A45)   46 format change without MUTE (A46; SCEN 1)
//  47 silence 99.999 ms (A47; SCEN 1)   48 wrong ECC syndrome (A48; SCEN 2)   49 U-bit CRC (A49; SCEN 3)   50 U-bit count 44 (A50; SCEN 3)
