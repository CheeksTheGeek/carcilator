// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Reference HDMI 2.1 source for ALLM / EMP / VRR / FVA, written from the specification text (HDMI 2.1 sections 7.6, 8.8, 10.2, 10.10, 10.11), independently of the Rust models:
// a raster generator with VRR (MVRR lines added to the vertical front porch) and FVA (vertical timing x FVA_Factor at FVA_Factor x the line rate, Table 7-12), and a packet
// scheduler that sends, in the vertical blanking of every frame (the MTW), an HF-VSIF (ALLM_Mode), the Video Timing EMP, a vendor specific EM Data Set of three EMPs (DS_Type 0)
// and a frame synchronous vendor set of two EMPs (Sync = 1, sent early in the blanking: inside the FAPA). Packets leave byte-serially: HB0, HB1, HB2, PB0 .. PB27.
//   SCEN 0: ALLM + EMP only, 1: VRR, 2: VRR + FVA (factor 2), 3: VRR with M_CONST (MVRR alternates between two values)
// All stimulus depends on `seed` (+SEED=n in the testbench): ALLM_Mode on / off frames, MVRR values, payload epochs.
// `fault` selects one defect (see the table at the end of the file; 0 = none).
`timescale 1ps/1ps

module ext_src #(
  parameter int H = 32, parameter int VA = 8, parameter int VF = 6, parameter int VS = 2, parameter int VB = 4,
  parameter int FAULT_FROM = 12
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [31:0] seed,
  input  logic [7:0]  fault,
  input  integer      scen,
  input  integer      mr,
  input  integer      frames_n,
  output logic        vact,
  output logic        vs,
  output logic        line_tick,
  output logic [15:0] l2a,
  output logic        pkt_vld,
  output logic        pkt_sop,
  output logic [7:0]  pkt_byte,
  output logic        done,
  output logic        allm_o
);
  localparam int LCMAX = H;
  logic [31:0] rnd;
  integer ln, col, total, nfront, fa, lc, frame, fno;
  integer fmod, mval, mprev, pf, bnd, t_old, lc_old, last_ep, vt_last, vt_cur;
  logic vrr_en, mconst, allm_mode, send_vtem, vend_new;
  integer epoch;
  logic [7:0] q [0:511];
  integer qn, qi, sb, gapc;
  logic busy;
  integer vend_missing_until;
  logic faulty;

  function automatic [31:0] nxt(input [31:0] x);
    logic [31:0] y;
    begin y = x ^ (x << 13); y = y ^ (y >> 17); y = y ^ (y << 5); nxt = y; end
  endfunction

  task automatic clr(input integer n);
    integer i;
    begin for (i = 0; i < 32; i = i + 1) q[n*32 + i] = 8'h00; end
  endtask

  task automatic setb(input integer n, input integer i, input [7:0] v);
    begin q[n*32 + i] = v; end
  endtask

  // PB k is byte 3 + k
  task automatic emp_first(input integer n, input first, input last, input new_f, input end_f, input [1:0] dst, input vfr, input sync,
                           input [7:0] org, input [15:0] tag, input [15:0] len);
    begin
      clr(n);
      setb(n, 0, 8'h7F);
      setb(n, 1, {first, last, 6'b000000});
      setb(n, 2, 8'h00);
      setb(n, 3, {new_f, end_f, dst, 1'b0, vfr, sync, 1'b0});
      setb(n, 5, org);
      setb(n, 6, tag[15:8]);
      setb(n, 7, tag[7:0]);
      setb(n, 8, len[15:8]);
      setb(n, 9, len[7:0]);
    end
  endtask

  task automatic emp_next(input integer n, input last, input [7:0] seq);
    begin
      clr(n);
      setb(n, 0, 8'h7F);
      setb(n, 1, {1'b0, last, 6'b000000});
      setb(n, 2, seq);
    end
  endtask

  task automatic mk_vsif(input integer n, input allm, input [7:0] ver, input badsum);
    integer i; logic [7:0] s;
    begin
      clr(n);
      setb(n, 0, 8'h81); setb(n, 1, 8'h01); setb(n, 2, 8'h05);
      setb(n, 4, 8'hD8); setb(n, 5, 8'h5D); setb(n, 6, 8'hC4); setb(n, 7, ver);
      setb(n, 8, {6'b000000, allm, 1'b0});
      s = 8'h00;
      for (i = 0; i < 9; i = i + 1) s = s + q[n*32 + i];
      setb(n, 3, badsum ? (8'h00 - s + 8'h01) : (8'h00 - s));
    end
  endtask

  // frame plan, evaluated at the start of each frame
  task automatic plan_frame;
    integer r, k;
    logic late;
    begin
      rnd = nxt(rnd);
      r = rnd[15:0];
      faulty = (fault != 0) && (pf >= FAULT_FROM);
      // ALLM_Mode: on for frames 4 .. 4 + 8 + seed-dependent, clear otherwise
      allm_mode = (pf >= 4 + (seed[1:0])) && ((pf < 14 + seed[2:0]) || (frames_n > 1000));
      fa = 1; mval = 0; vrr_en = 1'b0; mconst = 1'b0; send_vtem = 1'b0;
      case (scen)
        1: begin vrr_en = 1'b1; send_vtem = 1'b1; mval = r % (mr + 1); end
        2: begin vrr_en = 1'b1; send_vtem = 1'b1; fa = 2; mval = r % (mr + 1); end
        3: begin vrr_en = 1'b1; send_vtem = 1'b1; mconst = 1'b1; mval = 100 + ((pf / 3) & 1) ; end
        default: ;
      endcase
      if (scen == 3 && faulty && fault == 8'd24) mval = 100 + 2 * (pf & 1);
      if (faulty && fault == 8'd22 && pf == FAULT_FROM) mval = 60000;
      if (faulty && fault == 8'd23 && scen == 1) mval = -1;
      if (faulty && fault == 8'd28) mval = (pf & 1) ? 700 : 0;
      if (faulty && fault == 8'd21) begin vrr_en = 1'b0; mconst = 1'b1; mval = 0; send_vtem = 1'b1; end
      if (faulty && fault == 8'd27 && (pf & 1)) fa = 3;
      lc = H / fa;
      nfront = VF * fa + VA * (fa - 1) + mval;
      total = VA + nfront + VS * fa + VB * fa;
      epoch = pf / 5;
    end
  endtask

  // build the packet queue of the MTW that follows the active region of frame `pf`
  task automatic plan_packets;
    integer i, nn;
    logic newf;
    logic [7:0] fm1;
    begin
      nn = 0; qn = 0;
      // HF-VSIF
      mk_vsif(nn, allm_mode, (faulty && fault == 8'd1) ? 8'h02 : 8'h01, faulty && fault == 8'd2);
      nn = nn + 1;
      // synchronous vendor set B: 2 EMPs (length 30), DS_Type 1, Sync 1
      emp_first(nn, 1'b1, 1'b0, 1'b1, 1'b0, 2'd1, 1'b0, 1'b1, 8'h00, 16'h0005, 16'd30);
      setb(nn, 10, 8'h01); setb(nn, 11, 8'h02); setb(nn, 12, 8'h03);
      for (i = 3; i < 21; i = i + 1) setb(nn, 10 + i, (i + epoch));
      nn = nn + 1;
      emp_next(nn, 1'b1, 8'h01);
      for (i = 0; i < 9; i = i + 1) setb(nn, 3 + i, (i + 40));
      nn = nn + 1;
      // Video Timing EMP
      if (send_vtem && !(faulty && fault == 8'd25 && pf < FAULT_FROM + 5)) begin
        fm1 = fa - 1;
        if (fault == 8'd26) fm1 = 8'd0;
        vt_cur = {fm1[3:0], (faulty && fault == 8'd20) ? 2'b01 : 2'b00, mconst, vrr_en};
        emp_first(nn, 1'b1, 1'b1, (vt_cur != vt_last), 1'b0, 2'd0, 1'b1, (faulty && fault == 8'd15), 8'h01, 16'h0001, 16'd4);
        vt_last = vt_cur;
        setb(nn, 10, vt_cur);
        if (faulty && fault == 8'd5) setb(nn, 1, 8'h80);
        nn = nn + 1;
      end
      // vendor set A: 3 EMPs (length 50), DS_Type 0
      newf = (pf == 0) || (epoch != last_ep);
      if (faulty && fault == 8'd8) newf = 1'b1;
      if (faulty && fault == 8'd12 && pf >= FAULT_FROM && pf < FAULT_FROM + 12) begin
        // not transmitted for a number of MTWs (EM Data Set period)
      end else begin
        last_ep = epoch;
        emp_first(nn, 1'b1, 1'b0, newf, 1'b0, 2'd0, 1'b0, 1'b0, 8'h00, 16'h0004, 16'd50);
        setb(nn, 10, 8'h01); setb(nn, 11, 8'h02); setb(nn, 12, 8'h03);
        for (i = 3; i < 21; i = i + 1) setb(nn, 10 + i, (i * 7 + epoch));
        if (faulty && fault == 8'd3) setb(nn, 1, 8'h81);
        if (faulty && fault == 8'd6) setb(nn, 4, 8'h01);
        nn = nn + 1;
        if (faulty && fault == 8'd11 && pf == FAULT_FROM) begin
          // the set stops after its first EMP; the Video Timing EMP follows it (a new data set starts)
          emp_first(nn, 1'b1, 1'b1, 1'b1, 1'b1, 2'd2, 1'b0, 1'b0, 8'h02, 16'h0105, 16'd4);
          nn = nn + 1;
        end else if (faulty && fault == 8'd10 && pf == FAULT_FROM) begin
          emp_next(nn, 1'b0, 8'h01);
          nn = nn + 1;
        end else begin
          emp_next(nn, 1'b0, (faulty && fault == 8'd4) ? 8'h05 : 8'h01);
          for (i = 0; i < 28; i = i + 1) setb(nn, 3 + i, ((21 + i) * 7 + epoch));
          nn = nn + 1;
          emp_next(nn, 1'b1, (faulty && fault == 8'd4) ? 8'h06 : 8'h02);
          for (i = 0; i < 1; i = i + 1) setb(nn, 3 + i, ((49) * 7 + epoch));
          nn = nn + 1;
          if (faulty && fault == 8'd9) begin
            // the whole set a second time in the same MTW
            for (i = 0; i < 32; i = i + 1) q[nn*32 + i] = q[(nn-3)*32 + i];
            setb(nn, 3, 8'h00);
            nn = nn + 1;
            for (i = 0; i < 32; i = i + 1) q[nn*32 + i] = q[(nn-3)*32 + i];
            nn = nn + 1;
            for (i = 0; i < 32; i = i + 1) q[nn*32 + i] = q[(nn-3)*32 + i];
            nn = nn + 1;
          end
        end
      end
      // other faults carried by extra packets
      if (faulty && fault == 8'd7) begin
        emp_first(nn, 1'b1, 1'b1, 1'b0, 1'b1, 2'd2, 1'b0, 1'b0, 8'h02, 16'h0105, 16'd4);
        nn = nn + 1;
      end
      if (faulty && fault == 8'd14) begin
        emp_first(nn, 1'b1, 1'b1, 1'b1, 1'b0, 2'd1, 1'b0, 1'b0, 8'h03, 16'h0009, 16'd4);
        nn = nn + 1;
      end
      qn = nn;
    end
  endtask

  initial begin
    rnd = 32'h1234_5678; ln = 0; col = 0; frame = 0; fno = 0; done = 1'b0; busy = 1'b0;
    qn = 0; qi = 0; sb = 0; gapc = 0; total = 1; lc = H; fa = 1; epoch = 0; mval = 0; mprev = 0; faulty = 1'b0;
    vact = 1'b0; vs = 1'b0; line_tick = 1'b0; l2a = 16'd0; pkt_vld = 1'b0; pkt_sop = 1'b0; pkt_byte = 8'h00;
    allm_mode = 1'b0; vrr_en = 1'b0; mconst = 1'b0; send_vtem = 1'b0; vend_new = 1'b0; vend_missing_until = 0; pf = 0; bnd = 0; last_ep = -1; vt_last = -1; vt_cur = 0;
  end

  logic started;
  integer rem;
  always @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      ln <= 0; col <= 0; fno <= 0; started <= 1'b0; rnd = (seed ^ 32'h1234_5678) | ((seed == 32'h1234_5678) ? 32'd1 : 32'd0); done <= 1'b0;
      vact <= 1'b0; vs <= 1'b0; line_tick <= 1'b0; pkt_vld <= 1'b0; pkt_sop <= 1'b0; busy <= 1'b0;
    end else begin
      line_tick <= 1'b0; pkt_vld <= 1'b0; pkt_sop <= 1'b0;
      t_old = total; lc_old = lc; bnd = (col == lc - 1) && (ln == total - 1);
      if (!started) begin
        started <= 1'b1;
        pf = 0; plan_frame; plan_packets;
        ln <= 0; col <= 0; qi <= 0; sb <= 0; gapc <= 0; busy <= 1'b0;
        vact <= 1'b1; vs <= 1'b0; line_tick <= 1'b1; l2a <= 16'd0;
      end else begin
        // raster
        if (col == lc - 1) begin
          col <= 0;
          if (ln == total - 1) begin
            // next frame
            fno <= fno + 1;
            if (fno + 1 >= frames_n) done <= 1'b1;
            pf = fno + 1; plan_frame; plan_packets;
            ln <= 0; qi <= 0; sb <= 0; gapc <= 0; busy <= 1'b0;
            vact <= 1'b1; vs <= 1'b0; line_tick <= 1'b1; l2a <= 16'd0;
          end else begin
            ln <= ln + 1;
            line_tick <= 1'b1;
            vact <= ((ln + 1) < VA);
            vs <= ((ln + 1) >= VA + nfront) && ((ln + 1) < VA + nfront + VS * fa);
            l2a <= ((ln + 1) < VA) ? 16'd0 : (total - (ln + 1));
          end
        end else begin
          col <= col + 1;
        end
        // packet serializer: only in the vertical blanking, and only if the packet ends before the next active region
        rem = (t_old - ln) * lc_old - col;
        if (bnd) begin
          // frame boundary: the queue of the new frame starts after the active region
        end else if (busy) begin
          pkt_vld <= 1'b1; pkt_byte <= q[qi*32 + sb]; pkt_sop <= (sb == 0);
          if (sb == 30) begin busy <= 1'b0; qi <= qi + 1; sb <= 0; gapc <= 0; end else sb <= sb + 1;
        end else begin
          gapc <= gapc + 1;
          if (ln >= VA && qi < qn && gapc >= 2 && rem >= 36) begin
            busy <= 1'b1; pkt_vld <= 1'b1; pkt_byte <= q[qi*32]; pkt_sop <= 1'b1; sb <= 1;
          end
        end
      end
    end
  end

  assign allm_o = allm_mode;
endmodule

// The sink side of ALLM (HDMI 2.1 10.11): low-latency mode = ALLM_Mode of the last HF-VSIF after DELAY clocks (the specification asks for 1 s at most).
module ext_sink #(parameter int DELAY = 100) (
  input  logic       clk,
  input  logic       pkt_vld,
  input  logic       pkt_sop,
  input  logic [7:0] pkt_byte,
  output logic       ll
);
  integer bi, cnt;
  logic [7:0] hb0, o1, o2, o3, p5;
  logic mode, pend, tgt;
  initial begin ll = 1'b0; bi = 0; cnt = 0; mode = 1'b0; pend = 1'b0; tgt = 1'b0; end
  always @(posedge clk) begin
    if (pkt_vld) begin
      if (pkt_sop) bi = 0;
      case (bi)
        0: hb0 = pkt_byte;
        4: o1 = pkt_byte;
        5: o2 = pkt_byte;
        6: o3 = pkt_byte;
        8: begin
          p5 = pkt_byte;
          if (hb0 == 8'h81 && o1 == 8'hD8 && o2 == 8'h5D && o3 == 8'hC4 && p5[1] != mode) begin
            mode = p5[1];
            pend = 1'b1; tgt = mode; cnt = 0;
          end
        end
        default: ;
      endcase
      bi = bi + 1;
    end
    if (pend) begin
      cnt = cnt + 1;
      if (cnt >= DELAY) begin ll <= tgt; pend = 1'b0; end
    end
  end
endmodule

// fault table (`fault`, active from frame FAULT_FROM):
//  1 HF-VSIF version 2 (L2)      2 HF-VSIF checksum (L3)        3 EMP HB1 reserved bit (M1)    4 Sequence_Index (M2)        5 Last cleared on the Video Timing EMP (M3)
//  6 PB1 reserved (M4)           7 DS_Type 2 with New = 0 (M5)  8 New set on an unchanged DS_Type 0 payload (M7)   9 vendor set twice in the MTW (M9)
//  10 set not completed (M10)    11 set interrupted by a unique set (M11)   12 vendor set missing for 12 MTWs (M12)   14 unsupported set (M14)
//  15 Video Timing EMP with Sync = 1 (M15)   20 VTEM reserved bit (V1)   21 M_CONST with VRR_EN = 0 (V2)   22 MVRR too large (V10)   23 MVRR negative (V12)
//  24 M_CONST with values 100 / 102 (V14)    25 no Video Timing EMP for 5 frames (V18)   26 FVA_Factor_M1 always 0 (V8)   27 FVA_Factor changes (V7)   28 MVRR jumps (V13)
