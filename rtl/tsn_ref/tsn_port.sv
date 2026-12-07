// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference of the transmitting side of a TSN Bridge Port at a 10 Gb/s XGMII (64-bit columns, 156.25 MHz), written from IEEE Std 802.1Q-2022 8.6.5 .. 8.6.9, 6.7.2 and
// 34 and IEEE Std 802.3-2022 Clause 99: eight queues (one per traffic class, the identity Traffic Class Table), strict priority transmission selection, the credit-based shaper
// (8.6.8.2) on the classes of the scenario, the transmission gates of tsn_gcl.sv with the guard band of 8.6.8.4 and 12.4.2.2 (20 octets of media-dependent overhead), queueMaxSDU
// (6.5.2 b8), an ingress stage (per-stream filtering and policing of 8.6.5: stream filters, maximum SDU, stream gates with IPV and octet budgets, flow meters, the counters), the
// per-stream shapers of an end-station Talker (34.6.1.1), and frame preemption (mPackets of Clause 99, Set-And-Hold-MAC / Set-And-Release-MAC with holdAdvance and releaseAdvance).
// The frames queued are those of the scenario SCN of tools/tsn/sched.txt (the n-th enq line is frame id n); with +SEED=n (1 .. 20) the scenario is the generated variant of
// tools/tsn/sched_seeds.txt. Nothing here reads crates/tsn.
//
// Per column (edge at time E, E a multiple of 6400 ps): the frames of the scenario due at this column are queued (or enter the ingress stage / the Talker); if the line is free the highest
// class that has a frame, whose gate is open, which fits before the next gate-close event and whose credit is not negative, starts (Start in lane 0 of this column); the credit of every
// shaped queue is integrated octet time by octet time. Side bands for the monitor, valid for the column of this edge: gate (OperGateStates), ovr (TransmissionOverrun), enq_* (the frame
// queued in this column), rx_* (the decision of the ingress stage for the frame received in this column) and rxc_* (the counters of the stream filters, one per column in turn), tk_* (a
// frame leaving the Talker's per-stream queue) and hold_req / rel_req (the requests to the MAC Merge sublayer).
//
//   +FAULT=n  1 TSN-G1  class 0 ignores its gate       2 TSN-G2 guard band without the 12 octet gap     3 TSN-G3 queueMaxSDU not enforced     4 TSN-G4 gate side band one column late
//             5 TSN-G5  overrun counter counts one extra       6 TSN-S1 lowest class first    7 TSN-S2 five columns of selection delay    8 TSN-S3 second frame of class 5 first
//             9 TSN-S4  priority 5 transmitted as priority 4    12 TSN-U1 the gate side band is X for one idle column      10 TSN-C1 credit ignored    11 TSN-C1 credit accrues while the gate is closed
//             40 TSN-F1 an SDU one octet over the maximum passes      41 TSN-F2 a closed stream gate passes frames      42 TSN-F3 one octet more than the octets left passes
//             43 TSN-F4 no permanent discarding      44 TSN-F5 the IPV of a stream gate is not applied (null)      45 TSN-F6 the flow meter counts one octet less (a frame one octet too long is green)
//             46 TSN-F7 a frame that matches no stream filter is discarded      47 TSN-F8 not-passing-frame counted twice      48 TSN-BR1 the frame is queued by its priority, not its IPV
//             49 TSN-BR2 an IPV frame is transmitted with the IPV as its priority      50 TSN-F6 yellow frames are not marked drop eligible
//             51 TSN-E1 a best effort frame uses the SR class priority      52 TSN-E2 the first frame of the first stream is one octet longer than MaxFrameSize
//             53 TSN-E3 the per-stream shaper ignores its credit      54 TSN-E4 the class idleSlope is the sum less the last stream
//             60 TSN-P1 preemptable priorities shorter than 300 octets are sent as express      61 TSN-P2 the hold is ignored      62 TSN-P3 the release is followed by six idle columns
//             63 TSN-P4 an express frame does not interrupt a preemptable frame      64 TSN-P5 the hold request of the second window is issued 8 columns late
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
  output logic        rx_v,
  output logic [15:0] rx_id,
  output logic [3:0]  rx_dec,
  output logic [3:0]  rx_ipv,
  output logic        rx_de,
  output logic [3:0]  rx_q,
  output logic [7:0]  rxc_i,
  output logic [15:0] rxc_v,
  output logic        tk_v,
  output logic [15:0] tk_stream,
  output logic [2:0]  tk_prio_o,
  output logic [15:0] tk_msdu,
  output logic [63:0] tk_slope,
  output logic        hold_req,
  output logic        rel_req,
  output logic        done
);
  `include "tsn_sched.svh"
  integer seed, shift, scn_i;
  reg [7:0] gate;
  reg [255:0] ttc_ps;
  wire [15:0] ccerr_w;
  tsn_gcl #(.SCN(SCN), .PERIOD(PERIOD), .ORIGIN(ORIGIN)) gcl (.clk(clk), .rst_n(rst_n), .fault(fault), .gate(gate), .ttc_ps(ttc_ps), .ccerr(ccerr_w));

  // queues: per class a ring of frame ids; per frame its length and priority
  integer q_id [0:7][0:63];
  integer q_head [0:7];
  integer q_cnt [0:7];
  integer f_len [1:256];
  integer f_prio [1:256];
  integer f_col [1:256];
  integer f_h [1:256];
  integer f_ipv [1:256];
  integer nxt;                 // next frame of the scenario to queue
  integer sent;                // frames transmitted
  longint credit [0:7];
  integer ovr;
  integer cyc;
  // transmit state
  integer busy;                // 1: a frame (mPacket) is on the line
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
      if (fault == 8'd49 && f_ipv[id] >= 0) pcp = f_ipv[id];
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

  // ------------------------------------------------------------------------------------------------------------------------------------------------------------------
  // ingress stage (8.6.5): stream filters, stream gates, flow meters
  longint sg_base;
  integer sgl_k [0:3];
  integer sgl_i [0:3];
  integer sgl_left [0:3];
  reg sg_inv [0:3];
  reg sg_oct [0:3];
  reg sf_blk [0:5];
  longint cnt [0:47];
  longint mc [0:1];
  longint me [0:1];
  longint ml [0:1];
  reg mred [0:1];
  integer ps_dec, ps_ipv, ps_q;
  reg ps_de;
  integer scan_i;

  task ps_ingress(input integer id, input longint t);
    integer fi, gi, mi, ii, kk, cur, sdu, handle, prio, plen, left, ex;
    longint off, acc, dt, over, cap_c, cap_e, nd;
    reg g_open, has, drop_any;
    integer g_ipv;
    begin
      ps_dec = 0; ps_ipv = -1; ps_de = 0;
      handle = f_h[id]; prio = f_prio[id]; plen = f_len[id]; sdu = plen - 22;
      fi = -1;
      for (ii = ps_nf - 1; ii >= 0; ii = ii - 1) if ((sf_h[ii] < 0 || sf_h[ii] == handle) && (sf_p[ii] < 0 || sf_p[ii] == prio)) fi = ii;
      if (fi < 0) begin
        if (fault == 8'd46) ps_dec = 3;
      end else begin
        cnt[fi * 8 + 0] = cnt[fi * 8 + 0] + 1;
        if (sf_blk[fi]) begin
          cnt[fi * 8 + 2] = cnt[fi * 8 + 2] + 1; ps_dec = 2;
        end else if (sf_max[fi] > 0 && sdu > sf_max[fi] + ((fault == 8'd40) ? 1 : 0)) begin
          cnt[fi * 8 + 2] = cnt[fi * 8 + 2] + 1; ps_dec = 1;
          if (sf_f[fi] & 1) sf_blk[fi] = 1;
        end else begin
          cnt[fi * 8 + 1] = cnt[fi * 8 + 1] + 1;
          gi = sf_g[fi];
          // operational stream gate state and IPV specification
          has = 0; g_open = 1; g_ipv = -1; kk = 0; cur = 0;
          if (!(t < sg_base || sg_cyc[gi] == 0 || sg_n[gi] == 0)) begin
            kk = (t - sg_base) / sg_cyc[gi]; off = (t - sg_base) % sg_cyc[gi]; acc = 0;
            for (ii = 0; ii < sg_n[gi]; ii = ii + 1) if (acc <= off) begin cur = ii; acc = acc + ((sg_iv[gi * 8 + ii] == 0) ? 1000 : sg_iv[gi * 8 + ii]); end
            has = 1; g_open = sg_open[gi * 8 + cur]; g_ipv = sg_ipv[gi * 8 + cur];
          end
          drop_any = 0;
          if ((sg_flags[gi] & 1) && sg_inv[gi] && fault != 8'd43) begin ps_dec = 4; drop_any = 1; end
          else if ((sg_flags[gi] & 2) && sg_oct[gi]) begin ps_dec = 6; drop_any = 1; end
          else if (!g_open && !(fault == 8'd41 && gi == 0)) begin
            ps_dec = 3; drop_any = 1;
            if (sg_flags[gi] & 1) sg_inv[gi] = 1;
          end else if (has) begin
            if (!(sgl_k[gi] == kk && sgl_i[gi] == cur)) begin sgl_k[gi] = kk; sgl_i[gi] = cur; sgl_left[gi] = sg_om[gi * 8 + cur]; end
            left = sgl_left[gi];
            if (left >= 0) begin
              if (sdu > left + ((fault == 8'd42) ? 1 : 0)) begin
                ps_dec = 5; drop_any = 1;
                if (sg_flags[gi] & 2) sg_oct[gi] = 1;
              end else sgl_left[gi] = left - sdu;
            end
          end
          if (drop_any) cnt[fi * 8 + 4] = cnt[fi * 8 + 4] + ((fault == 8'd47) ? 2 : 1);
          else begin
            cnt[fi * 8 + 3] = cnt[fi * 8 + 3] + 1;
            ps_ipv = (fault == 8'd44) ? -1 : (g_ipv);
            if (!has) ps_ipv = -1;
            mi = sf_m[fi];
            if (mi >= 0) begin
              // flow meter (8.6.5.5): token buckets in 10^-12 bit
              cap_c = mt_cbs[mi] * 8000000000000; cap_e = mt_ebs[mi] * 8000000000000;
              dt = t - ml[mi]; if (dt < 0) dt = 0; if (dt > 400000000) dt = 400000000;
              if (t > ml[mi]) ml[mi] = t;
              mc[mi] = mc[mi] + mt_cir[mi] * dt;
              over = mc[mi] - cap_c; if (over < 0) over = 0;
              mc[mi] = mc[mi] - over;
              me[mi] = me[mi] + mt_eir[mi] * dt;
              if (mt_f[mi] & 1) me[mi] = me[mi] + over;
              if (me[mi] > cap_e) me[mi] = cap_e;
              nd = ((fault == 8'd45) ? (plen - 1) : plen) * 8000000000000;
              if ((mt_f[mi] & 4) && mred[mi]) begin ps_dec = 7; cnt[fi * 8 + 5] = cnt[fi * 8 + 5] + 1; end
              else if (mc[mi] >= nd) mc[mi] = mc[mi] - nd;
              else if (me[mi] >= nd) begin
                me[mi] = me[mi] - nd;
                if (mt_f[mi] & 2) begin ps_dec = 8; cnt[fi * 8 + 5] = cnt[fi * 8 + 5] + 1; end
                else ps_de = (fault == 8'd50) ? 0 : 1;
              end else begin
                ps_dec = 7; cnt[fi * 8 + 5] = cnt[fi * 8 + 5] + 1;
                if (mt_f[mi] & 4) mred[mi] = 1;
              end
            end
          end
        end
      end
    end
  endtask

  // ------------------------------------------------------------------------------------------------------------------------------------------------------------------
  // Talker: per-stream credit-based shapers (34.6.1.1)
  integer sq_id [0:3][0:63];
  integer sq_head [0:3];
  integer sq_cnt [0:3];
  longint scr [0:3];
  longint s_last [0:3];
  longint s_busy [0:3];
  integer si, sidx;
  longint sw_ps, dt1, dt2;

  // ------------------------------------------------------------------------------------------------------------------------------------------------------------------
  // frame preemption
  integer m_busy, m_kind, m_pos, m_nd, m_start, pf_id, pf_sent, pf_len, pf_fc, cur_fc, pf_nfrag, pf_pending, m_crcv, m_final;
  reg [7:0] m_crc [0:3];
  reg [7:0] pb [0:1535];
  reg used;
  integer pbi;
  longint hs_off [0:3];
  longint he_off [0:3];
  integer nwin;
  longint tcol, base_ps, cyc_ps, wstart, wend, kcyc;
  reg hold_adv, hold_now, express_wait, want_cut, can_start_pre, rel_gap;
  integer wi, kk2, fcrc_n;
  reg [31:0] mcrc_v;
  longint t_col;

  initial begin
    if (!$value$plusargs("SEED=%d", seed)) seed = 0;
    scn_i = scn_index(SCN, seed);
    scn_load(scn_i);
    shift = 5 * (seed % 7);
    for (i = 0; i < e_n; i = i + 1) begin f_len[i + 1] = e_len[i]; f_prio[i + 1] = e_prio[i]; f_h[i + 1] = e_h[i]; f_ipv[i + 1] = -1; f_col[i + 1] = e_col[i] + ORIGIN + shift; end
    for (i = 0; i < 8; i = i + 1) begin q_head[i] = 0; q_cnt[i] = 0; credit[i] = 0; end
    for (i = 0; i < 4; i = i + 1) begin sq_head[i] = 0; sq_cnt[i] = 0; scr[i] = 0; s_last[i] = 0; s_busy[i] = 0; sgl_k[i] = -1; sgl_i[i] = -1; sgl_left[i] = -1; sg_inv[i] = 0; sg_oct[i] = 0; end
    for (i = 0; i < 6; i = i + 1) sf_blk[i] = 0;
    for (i = 0; i < 48; i = i + 1) cnt[i] = 0;
    for (i = 0; i < 2; i = i + 1) begin mc[i] = mt_cbs[i] * 8000000000000; me[i] = mt_ebs[i] * 8000000000000; ml[i] = 0; mred[i] = 0; end
    sg_base = (ORIGIN + shift) * PERIOD;
    gate_prev = 8'hFF;
    nxt = 0; sent = 0; ovr = 0; busy = 0; pos = 0; free_cyc = 0; started = 0; delay_cols = 0; quiet = 0; scan_i = 0;
    m_busy = 0; m_kind = 0; m_pos = 0; m_nd = -1; pf_pending = 0; pf_fc = 0; cur_fc = 0; pf_nfrag = 0; pf_sent = 0; pf_len = 0; pf_id = 0;
    // the hold / release windows of the gate control list (8.6.8.4 Table 8-7): offsets within the cycle
    nwin = 0; base_ps = (ORIGIN + shift) * PERIOD; cyc_ps = g_cycle_ps; tt = 0;
    for (i = 0; i < 4; i = i + 1) begin hs_off[i] = 0; he_off[i] = 0; end
    begin : wscan
      reg inwin;
      inwin = 0;
      for (i = 0; i < g_n; i = i + 1) begin
        if (g_kind[i] == 1 && !inwin) begin hs_off[nwin] = tt; inwin = 1; end
        if (g_kind[i] == 2 && inwin) begin he_off[nwin] = tt; nwin = nwin + 1; inwin = 0; end
        tt = tt + g_iv_ps[i];
      end
    end
    // the class idleSlope of the Talker queue of the first stream's priority: the sum of the idleSlope of the streams using it (34.6.1.1)
    tk_slope = 0;
    for (i = 0; i < tk_n; i = i + 1) if (tk_prio[i] == tk_prio[0]) tk_slope = tk_slope + tk_bw[i];
    if (fault == 8'd54 && tk_n > 0) tk_slope = tk_slope - tk_bw[tk_n - 1];
    if (fault == 8'd52 && tk_n > 0) begin
      for (i = 0; i < e_n; i = i + 1) if (e_h[i] == tk_id[0] && f_len[i + 1] - 22 == tk_maxf[0]) begin f_len[i + 1] = f_len[i + 1] + 1; i = e_n; end
    end
    tx_d = 64'h0707070707070707; tx_c = 8'hFF; gate_q = 8'hFF; ovr_q = 0; ccerr_q = 0; enq_v = 0; enq_prio = 0; enq_len = 0; enq_id = 0; done = 0;
    rx_v = 0; rx_id = 0; rx_dec = 0; rx_ipv = 4'd8; rx_de = 0; rx_q = 0; rxc_i = 0; rxc_v = 0; tk_v = 0; tk_stream = 0; tk_prio_o = 0; tk_msdu = 0; hold_req = 0; rel_req = 0;
  end

  // queue frame `id` into class `qc`
  task push_q(input integer id, input integer qc);
    begin
      if (!(q_sdu[qc] > 0 && f_len[id] - 22 > q_sdu[qc] && fault != 8'd3)) begin
        q_id[qc][(q_head[qc] + q_cnt[qc]) % 64] = id;
        q_cnt[qc] = q_cnt[qc] + 1;
      end
    end
  endtask

  // the express / preemptable decision of the next mPacket: pick the highest class with `want_pre` selecting the preemptable (1) or express (0) classes
  function automatic integer pick_class(input integer want_pre);
    integer k, r;
    begin
      r = -1;
      for (k = 7; k >= 0; k = k - 1) if (r < 0 && q_cnt[k] > 0 && ((((pre_mask >> k) & 1) == want_pre) || (want_pre == 0 && fault == 8'd60 && ((pre_mask >> k) & 1) == 1 && f_len[q_id[k][q_head[k]]] < 300))) r = k;
      pick_class = r;
    end
  endfunction

  always @(posedge clk) begin
    if (rst_n) begin
      cyc = $time / PERIOD;
      t_col = cyc * PERIOD;
      enq_v <= 1'b0; rx_v <= 1'b0; tk_v <= 1'b0; hold_req <= 1'b0; rel_req <= 1'b0; used = 0;
      // 1. frames of the scenario queued in this column
      while (nxt < e_n && f_col[nxt + 1] <= cyc) begin
        tc = f_prio[nxt + 1];
        if (ps_nf > 0) begin
          ps_ingress(nxt + 1, t_col);
          if (ps_dec == 0) begin
            ps_q = (ps_ipv >= 0 && fault != 8'd48) ? ps_ipv : tc;
            f_ipv[nxt + 1] = ps_ipv;
            push_q(nxt + 1, ps_q);
          end else ps_q = 0;
          rx_v <= 1'b1; rx_id <= nxt + 1; rx_dec <= ps_dec; rx_ipv <= (ps_ipv >= 0) ? ps_ipv : 8; rx_de <= ps_de; rx_q <= ps_q;
        end else if (tk_en && f_h[nxt + 1] > 0) begin
          sidx = -1;
          for (si = 0; si < tk_n; si = si + 1) if (tk_id[si] == f_h[nxt + 1]) sidx = si;
          sq_id[sidx][(sq_head[sidx] + sq_cnt[sidx]) % 64] = nxt + 1;
          sq_cnt[sidx] = sq_cnt[sidx] + 1;
        end else begin
          if (tk_en && fault == 8'd51) begin tc = tk_prio[0]; f_prio[nxt + 1] = tk_prio[0]; end
          push_q(nxt + 1, tc);
          enq_v <= 1'b1; used = 1; enq_prio <= tc; enq_len <= f_len[nxt + 1]; enq_id <= nxt + 1;
          if (tk_en) begin tk_v <= 1'b1; tk_stream <= 0; tk_prio_o <= tc; tk_msdu <= f_len[nxt + 1] - 22; end
        end
        nxt = nxt + 1;
      end
      // 1b. the Talker: per-stream credit (picobits), release of the head frame of a stream with credit >= 0
      if (tk_en) begin
        for (si = 0; si < tk_n; si = si + 1) begin
          // credit from s_last to t_col: sendSlope while the stream's frame is on the wire (until s_busy), idleSlope after
          dt1 = (s_busy[si] > s_last[si]) ? ((s_busy[si] < t_col) ? s_busy[si] - s_last[si] : t_col - s_last[si]) : 0;
          dt2 = t_col - s_last[si] - dt1;
          scr[si] = scr[si] + (tk_bw[si] - 10000000000) * dt1 + tk_bw[si] * dt2;
          s_last[si] = t_col;
          if (sq_cnt[si] == 0 && scr[si] > 0 && s_busy[si] <= t_col) scr[si] = 0;
          if (sq_cnt[si] > 0 && (scr[si] >= 0 || fault == 8'd53) && !used && s_busy[si] <= t_col) begin
            tx_id = sq_id[si][sq_head[si]];
            sq_head[si] = (sq_head[si] + 1) % 64; sq_cnt[si] = sq_cnt[si] - 1;
            push_q(tx_id, f_prio[tx_id]);
            enq_v <= 1'b1; used = 1; enq_prio <= f_prio[tx_id]; enq_len <= f_len[tx_id]; enq_id <= tx_id;
            tk_v <= 1'b1; tk_stream <= tk_id[si]; tk_prio_o <= f_prio[tx_id]; tk_msdu <= f_len[tx_id] - 22;
            s_busy[si] = t_col + (tk_oh[si] + f_len[tx_id] - 22) * 800;
          end
        end
      end
      // 2. transmission selection when the line is free
      if (pre_mask != 0) begin
        // ---- frame preemption: mPackets ----
        tcol = t_col;
        hold_adv = 0; hold_now = 0; rel_gap = 0;
        if (tcol >= base_ps && cyc_ps > 0) begin
          kcyc = (tcol - base_ps) / cyc_ps;
          for (kk2 = 0; kk2 < 2; kk2 = kk2 + 1) for (wi = 0; wi < nwin; wi = wi + 1) begin
            wstart = base_ps + (kcyc + kk2) * cyc_ps + hs_off[wi]; wend = base_ps + (kcyc + kk2) * cyc_ps + he_off[wi];
            if (tcol >= wstart - 16 * PERIOD && tcol < wend) hold_adv = 1;
            if (tcol >= wstart && tcol < wend) hold_now = 1;
            if (tcol == wstart - 16 * PERIOD + ((fault == 8'd64 && wi == 1) ? 8 * PERIOD : 0)) hold_req <= 1'b1;
            if (tcol == wend - 8 * PERIOD) rel_req <= 1'b1;
          end
          kcyc = (tcol - base_ps) / cyc_ps - 1;
          if (kcyc >= 0) for (wi = 0; wi < nwin; wi = wi + 1) begin
            wend = base_ps + kcyc * cyc_ps + he_off[wi];
            if (tcol >= wend && tcol < wend + 6 * PERIOD && fault == 8'd62) rel_gap = 1;
          end
          kcyc = (tcol - base_ps) / cyc_ps;
          for (wi = 0; wi < nwin; wi = wi + 1) begin
            wend = base_ps + kcyc * cyc_ps + he_off[wi];
            if (tcol >= wend && tcol < wend + 6 * PERIOD && fault == 8'd62) rel_gap = 1;
          end
        end
        if (fault == 8'd61) begin hold_adv = 0; hold_now = 0; end
        if (!m_busy && cyc >= free_cyc) begin
          pick = pick_class(0);
          if (pick >= 0) begin
            // an express frame (SMD-E): the whole frame is the mPacket
            tx_tc = pick; tx_id = q_id[pick][q_head[pick]]; q_head[pick] = (q_head[pick] + 1) % 64; q_cnt[pick] = q_cnt[pick] - 1;
            tx_len = f_len[tx_id]; build(tx_id, f_prio[tx_id]);
            m_busy = 1; m_kind = 0; m_pos = 0; m_nd = tx_len; m_start = cyc; free_cyc = cyc + (20 + tx_len + 7) / 8; sent = sent + 1;
          end else if (!hold_adv && !rel_gap) begin
            if (pf_pending) begin
              m_busy = 1; m_kind = 2; m_pos = 0; m_nd = -1; m_start = cyc; pf_nfrag = pf_nfrag + 1;
            end else begin
              pick = pick_class(1);
              if (pick >= 0) begin
                tx_tc = pick; tx_id = q_id[pick][q_head[pick]]; q_head[pick] = (q_head[pick] + 1) % 64; q_cnt[pick] = q_cnt[pick] - 1;
                tx_len = f_len[tx_id]; build(tx_id, f_prio[tx_id]); sent = sent + 1;
                begin
                  pf_id = tx_id; pf_len = tx_len; for (pbi = 0; pbi < tx_len; pbi = pbi + 1) pb[pbi] = fb[pbi]; pf_sent = 0; pf_nfrag = 0; pf_fc = cur_fc; cur_fc = (cur_fc + 1) % 4;
                  m_busy = 1; m_kind = 1; m_pos = 0; m_nd = -1; m_start = cyc;
                end
              end
            end
          end
        end
        d = {8{8'h07}}; c = 8'hFF;
        if (m_busy) begin
          // a preemptable mPacket: decide the cut at the start of the column (the mCRC follows the mData octets sent so far)
          if (m_kind != 0 && m_nd < 0 && m_pos >= 8) begin
            express_wait = (pick_class(0) >= 0) && fault != 8'd63;
            want_cut = express_wait || hold_adv;
            if (want_cut && (m_pos - 8) >= 60 && (pf_len - (pf_sent + (m_pos - 8))) >= 64) begin
              m_nd = m_pos - 8;
              // mCRC (99.3.6): the FCS of the octets sent so far with the two octets of the lower order coefficients inverted
              mcrc_v = 32'hFFFFFFFF;
              for (fcrc_n = 0; fcrc_n < pf_sent + m_nd; fcrc_n = fcrc_n + 1) mcrc_v = crc_upd(mcrc_v, pb[fcrc_n]);
              mcrc_v = ~mcrc_v;
              m_crc[0] = mcrc_v[7:0]; m_crc[1] = mcrc_v[15:8]; m_crc[2] = ~mcrc_v[23:16]; m_crc[3] = ~mcrc_v[31:24];
              m_final = 0;
              free_cyc = m_start + (20 + m_nd + 4 + 7) / 8;
            end
          end
          for (j = 0; j < 8; j = j + 1) begin
            o = m_pos + j;
            if (m_kind != 0 && m_nd < 0 && o >= 8 && (pf_sent + (o - 8)) == pf_len - 4) begin
              // the data of the frame is complete: the final mPacket, its CRC field is the FCS of the frame
              m_nd = o - 8; m_final = 1;
              for (i = 0; i < 4; i = i + 1) m_crc[i] = pb[pf_len - 4 + i];
              free_cyc = m_start + (20 + m_nd + 4 + 7) / 8;
            end
            if (o == 0) begin d[8*j +: 8] = 8'hFB; c[j] = 1'b1; end
            else if (o < 6 || (o == 6 && m_kind != 2)) begin d[8*j +: 8] = 8'h55; c[j] = 1'b0; end
            else if (o == 6) begin d[8*j +: 8] = (m_kind == 2) ? ((pf_fc == 0) ? 8'h61 : (pf_fc == 1) ? 8'h52 : (pf_fc == 2) ? 8'h9E : 8'h2A) : 8'h55; c[j] = 1'b0; end
            else if (o == 7) begin
              if (m_kind == 0) d[8*j +: 8] = 8'hD5;
              else if (m_kind == 1) d[8*j +: 8] = (pf_fc == 0) ? 8'hE6 : (pf_fc == 1) ? 8'h4C : (pf_fc == 2) ? 8'h7F : 8'hB3;
              else d[8*j +: 8] = (((pf_nfrag - 1) % 4) == 0) ? 8'hE6 : (((pf_nfrag - 1) % 4) == 1) ? 8'h4C : (((pf_nfrag - 1) % 4) == 2) ? 8'h7F : 8'hB3;
              c[j] = 1'b0;
            end
            else if (m_nd < 0 || o < 8 + m_nd) begin
              d[8*j +: 8] = (m_kind == 0) ? fb[o - 8] : pb[pf_sent + (o - 8)]; c[j] = 1'b0;
            end
            else if (m_kind == 0 && o == 8 + m_nd) begin d[8*j +: 8] = 8'hFD; c[j] = 1'b1; end
            else if (m_kind != 0 && o < 8 + m_nd + 4) begin d[8*j +: 8] = m_crc[o - 8 - m_nd]; c[j] = 1'b0; end
            else if (m_kind != 0 && o == 8 + m_nd + 4) begin d[8*j +: 8] = 8'hFD; c[j] = 1'b1; end
          end
          m_pos = m_pos + 8;
          if (m_nd >= 0 && ((m_kind == 0 && m_pos >= 8 + m_nd + 1) || (m_kind != 0 && m_pos >= 8 + m_nd + 4 + 1))) begin
            m_busy = 0;
            if (m_kind != 0) begin
              pf_sent = pf_sent + m_nd;
              pf_pending = !m_final;
              if (m_final) pf_pending = 0;
            end
          end
        end
        tx_d <= d; tx_c <= c;
        gate_q <= gate;
      end else begin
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
      end
      gate_prev = gate;
      ovr_q <= ovr;
      ccerr_q <= ccerr_w;
      // the counters of the stream filters, one per column in turn
      if (ps_nf > 0) begin
        rxc_i <= scan_i; rxc_v <= cnt[scan_i];
        scan_i = scan_i + 1;
        if (scan_i % 8 == 6) scan_i = scan_i + 2;
        if (scan_i >= ps_nf * 8) scan_i = 0;
      end
      done <= (nxt >= e_n && !busy && !m_busy && !pf_pending && (q_cnt[0] + q_cnt[1] + q_cnt[2] + q_cnt[3] + q_cnt[4] + q_cnt[5] + q_cnt[6] + q_cnt[7] + sq_cnt[0] + sq_cnt[1] + sq_cnt[2] + sq_cnt[3]) == 0);
    end
  end
endmodule
