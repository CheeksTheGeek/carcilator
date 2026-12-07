// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of the transmitting side of a TSN Bridge Port at a 10 Gb/s XGMII (64-bit columns, 156.25 MHz), written from IEEE Std 802.1Q-2022 8.6.6 .. 8.6.9 and
// 34: eight queues (one per traffic class, the identity Traffic Class Table), strict priority transmission selection, the credit-based shaper (8.6.8.2) on the classes of the
// scenario, the transmission gates of tsn_gcl.sv with the guard band of 8.6.8.4 and 12.4.2.2 (20 octets of media-dependent overhead), queueMaxSDU (6.5.2 b8). The frames
// queued are those of the scenario SCN of tools/tsn/sched.txt (the n-th enq line is frame id n). Nothing here reads crates/tsn.
//
// Per column (edge at time E, E a multiple of 6400 ps): the frames of the scenario due at this column are queued; if the line is free the highest class that has a frame, whose gate
// is open, which fits before the next gate-close event and whose credit is not negative, starts (Start in lane 0 of this column); the credit of every shaped queue is integrated octet
// time by octet time. Side bands for the monitor, valid for the column of this edge: gate (OperGateStates), ovr (TransmissionOverrun), enq_* (the frame queued in this column).
//
//   +FAULT=n  1 TSN-G1  class 0 ignores its gate       2 TSN-G2 guard band without the 12 octet gap     3 TSN-G3 queueMaxSDU not enforced     4 TSN-G4 gate side band one column late
//             5 TSN-G5  overrun counter counts one extra       6 TSN-S1 lowest class first    7 TSN-S2 five columns of selection delay    8 TSN-S3 second frame of class 5 first
//             9 TSN-S4  priority 5 transmitted as priority 4    12 TSN-U1 the gate side band is X for one idle column      10 TSN-C1 credit ignored    11 TSN-C1 credit accrues while the gate is closed
`timescale 1ps/1ps

module tsn_port #(
  parameter integer SCN = 0,
  parameter integer PERIOD = 6400,
  parameter integer ORIGIN = 200
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  output logic [63:0] tx_d,
  output logic [7:0]  tx_c,
  output logic [7:0]  gate_q,
  output logic [15:0] ovr_q,
  output logic [15:0] ccerr_q,
  output logic        enq_v,
  output logic [2:0]  enq_prio,
  output logic [15:0] enq_len,
  output logic [15:0] enq_id,
  output logic        done
);
  `include "tsn_sched.svh"
  integer seed, shift;
  reg [7:0] gate;
  reg [255:0] ttc_ps;
  tsn_gcl #(.SCN(SCN), .PERIOD(PERIOD), .ORIGIN(ORIGIN)) gcl (.clk(clk), .rst_n(rst_n), .fault(fault), .gate(gate), .ttc_ps(ttc_ps));

  // queues: per class a ring of frame ids; per frame its length and priority
  integer q_id [0:7][0:63];
  integer q_head [0:7];
  integer q_cnt [0:7];
  integer f_len [1:128];
  integer f_prio [1:128];
  integer f_col [1:128];
  integer nxt;                 // next frame of the scenario to queue
  integer sent;                // frames transmitted
  integer expect_sent;         // frames that are not discarded
  longint credit [0:7];
  integer ovr;
  integer cyc;
  // transmit state
  integer busy;                // 1: a frame is on the line
  integer pos;                 // octet position of the next column in the frame
  integer free_cyc;            // first column at which the line is free
  integer tx_len, tx_tc, tx_id;
  integer delay_cols;
  reg [7:0] fb [0:1535];
  integer fb_len;
  reg started;
  integer i, j, tc, l, o, slot, pick, c2, e, hi, lo, cand, alt;
  reg [63:0] d;
  reg [7:0] c;
  reg [31:0] crc;
  reg [7:0] b;
  reg ctl, tx_slot, elig, ge, nonempty, q2;
  longint need, tt;
  reg [7:0] gate_prev;
  integer quiet, col_pos;
  reg col_active;

  function automatic [31:0] crc_upd(input [31:0] cc, input [7:0] bb);
    integer k;
    reg [31:0] x;
    begin
      x = cc ^ {24'd0, bb};
      for (k = 0; k < 8; k = k + 1) x = x[0] ? ((x >> 1) ^ 32'hEDB88320) : (x >> 1);
      crc_upd = x;
    end
  endfunction

  task build(input integer id, input integer prio_in);
    integer pcp, n, jj;
    begin
      pcp = prio_in;
      if (fault == 8'd9 && prio_in == 5) pcp = 4;
      n = 0;
      fb[0] = 8'h02; fb[1] = 8'h00; fb[2] = 8'h00; fb[3] = 8'h00; fb[4] = 8'h00; fb[5] = 8'h0B;
      fb[6] = 8'h02; fb[7] = 8'h00; fb[8] = 8'h00; fb[9] = 8'h00; fb[10] = 8'h00; fb[11] = 8'h0A;
      fb[12] = 8'h81; fb[13] = 8'h00;
      fb[14] = pcp << 5;
      fb[15] = (1 + id % 100);
      fb[16] = 8'h88; fb[17] = 8'hB5;
      fb[18] = id >> 8; fb[19] = id; fb[20] = prio_in;
      for (jj = 3; jj < f_len[id] - 22; jj = jj + 1) fb[18 + jj] = (id * 31 + jj * 7 + seed * 13) & 255;
      n = f_len[id] - 4;
      crc = 32'hFFFFFFFF;
      for (jj = 0; jj < n; jj = jj + 1) crc = crc_upd(crc, fb[jj]);
      crc = ~crc;
      fb[n] = crc[7:0]; fb[n + 1] = crc[15:8]; fb[n + 2] = crc[23:16]; fb[n + 3] = crc[31:24];
      fb_len = f_len[id];
    end
  endtask

  initial begin
    scn_load(SCN);
    if (!$value$plusargs("SEED=%d", seed)) seed = 0;
    shift = 5 * (seed % 7);
    for (i = 0; i < e_n; i = i + 1) begin f_len[i + 1] = e_len[i]; f_prio[i + 1] = e_prio[i]; f_col[i + 1] = e_col[i] + ORIGIN + shift; end
    expect_sent = 0;
    for (i = 0; i < e_n; i = i + 1) if (!(q_sdu[e_prio[i]] > 0 && e_len[i] - 22 > q_sdu[e_prio[i]])) expect_sent = expect_sent + 1;
    for (i = 0; i < 8; i = i + 1) begin q_head[i] = 0; q_cnt[i] = 0; credit[i] = 0; end
    gate_prev = 8'hFF;
    nxt = 0; sent = 0; ovr = 0; busy = 0; pos = 0; free_cyc = 0; started = 0; delay_cols = 0; quiet = 0;
    tx_d = 64'h0707070707070707; tx_c = 8'hFF; gate_q = 8'hFF; ovr_q = 0; ccerr_q = 0; enq_v = 0; enq_prio = 0; enq_len = 0; enq_id = 0; done = 0;
  end

  always @(posedge clk) begin
    if (rst_n) begin
      cyc = $time / PERIOD;
      enq_v <= 1'b0;
      // 1. frames of the scenario queued in this column
      while (nxt < e_n && f_col[nxt + 1] <= cyc) begin
        tc = f_prio[nxt + 1];
        if (!(q_sdu[tc] > 0 && f_len[nxt + 1] - 22 > q_sdu[tc] && fault != 8'd3)) begin
          q_id[tc][(q_head[tc] + q_cnt[tc]) % 64] = nxt + 1;
          q_cnt[tc] = q_cnt[tc] + 1;
        end
        enq_v <= 1'b1; enq_prio <= f_prio[nxt + 1]; enq_len <= f_len[nxt + 1]; enq_id <= nxt + 1;
        nxt = nxt + 1;
      end
      // 2. transmission selection when the line is free
      if (!busy && cyc >= free_cyc) begin
        if (delay_cols > 0) delay_cols = delay_cols - 1;
        pick = -1;
        for (e = 0; e < 8; e = e + 1) begin
          tc = (fault == 8'd6) ? e : 7 - e;
          if (pick < 0 && q_cnt[tc] > 0) begin
            alt = (fault == 8'd8 && tc == 5 && q_cnt[tc] > 1) ? 1 : 0;
            tx_id = q_id[tc][(q_head[tc] + alt) % 64];
            l = f_len[tx_id];
            ge = gate[tc] || (fault == 8'd1 && tc == 0);
            tt = ttc_ps[32*tc +: 32];
            need = (fault == 8'd2) ? (8 + l) * 800 : (20 + l) * 800;
            elig = ge && (need <= tt || (fault == 8'd1 && tc == 0 && !gate[0]));
            if (q_cbs[tc] > 0 && credit[tc] < 0 && fault != 8'd10) elig = 0;
            if (elig && fault == 8'd7 && quiet < 5 && (q_cnt[0] + q_cnt[1] + q_cnt[2] + q_cnt[3] + q_cnt[4] + q_cnt[5] + q_cnt[6] + q_cnt[7]) == 1) begin elig = 0; quiet = quiet + 1; end
            if (elig) begin pick = tc; c2 = alt; end
          end
        end
        if (pick >= 0) begin
          quiet = 0;
          tx_tc = pick;
          tx_id = q_id[pick][(q_head[pick] + c2) % 64];
          // remove from the queue (a second frame taken first: shift the first one behind)
          if (c2 == 1) begin
            q_id[pick][(q_head[pick] + 1) % 64] = q_id[pick][q_head[pick]];
          end
          q_head[pick] = (q_head[pick] + 1) % 64;
          q_cnt[pick] = q_cnt[pick] - 1;
          tx_len = f_len[tx_id];
          build(tx_id, f_prio[tx_id]);
          busy = 1; pos = 0;
          free_cyc = cyc + (20 + tx_len + 7) / 8;
          tt = ttc_ps[32*pick +: 32];
          if (tt < (8 + tx_len) * 800 && !(gate[pick] == 0)) ovr = ovr + 1;
          if (fault == 8'd5 && sent == 0) ovr = ovr + 1;
          sent = sent + 1;
        end
      end
      // 3. the column
      d = {8{8'h07}}; c = 8'hFF;
      col_pos = pos; col_active = busy;
      if (busy) begin
        for (j = 0; j < 8; j = j + 1) begin
          o = pos + j;
          if (o == 0) begin d[8*j +: 8] = 8'hFB; c[j] = 1'b1; end
          else if (o < 7) begin d[8*j +: 8] = 8'h55; c[j] = 1'b0; end
          else if (o == 7) begin d[8*j +: 8] = 8'hD5; c[j] = 1'b0; end
          else if (o < 8 + tx_len) begin d[8*j +: 8] = fb[o - 8]; c[j] = 1'b0; end
          else if (o == 8 + tx_len) begin d[8*j +: 8] = 8'hFD; c[j] = 1'b1; end
        end
        pos = pos + 8;
        if (pos >= 8 + tx_len + 1) busy = 0;
      end
      // 4. credit of the shaped queues, octet time by octet time over this column (8.6.8.2 f)): transmit is TRUE from the Start octet to the FCS of a frame of the class
      for (tc = 0; tc < 8; tc = tc + 1) begin
        if (q_cbs[tc] > 0) begin
          nonempty = q_cnt[tc] > 0;
          for (slot = 0; slot < 8; slot = slot + 1) begin
            tx_slot = col_active && tx_tc == tc && (col_pos + slot) < (8 + tx_len);
            ge = gate[tc] || (fault == 8'd11);
            if (tx_slot) credit[tc] = credit[tc] + q_up[tc] - 8;
            else if (ge) begin
              if (!nonempty) credit[tc] = (credit[tc] > 0) ? 0 : ((credit[tc] + q_up[tc] > 0) ? 0 : credit[tc] + q_up[tc]);
              else credit[tc] = credit[tc] + q_up[tc];
            end
          end
        end
      end
      tx_d <= d; tx_c <= c;
      gate_q <= (fault == 8'd12 && cyc == 199) ? 8'bxxxxxxxx : ((fault == 8'd4) ? gate_prev : gate);
      gate_prev = gate;
      ovr_q <= ovr;
      done <= (sent >= expect_sent && nxt >= e_n && !busy);
    end
  end
endmodule
