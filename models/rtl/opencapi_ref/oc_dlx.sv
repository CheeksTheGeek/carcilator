// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Independent SystemVerilog reference of the device side data link layer (DLX) of OpenCAPI, written from the OpenCAPI Data Link Layer (DL 3.0 / 3.1 / 4.0) Architecture
// Specification 2.0 (section numbers in the comments) and the rule catalogue of docs/ref/opencapi/rules.md. Not derived from crates/opencapi.
//
// One clock = one flit slot (66 UI of a x8 link at 25.78125 Gbps = 2560 ps). The wire carries one "beat" per slot (the model does not reproduce 64/66 encoding, lane
// multiplexing or the scrambler): kind 0 zeros, 1 pattern A, 2 pattern B (bn = repeats of x'FF00', 2.1), 3 sync, 4 a 64-bit training block (TS1 / TS2 / TS3 / deskew
// marker, 2.3, 2.4), 5 a 64-byte flit. Short idle flits (DL 3.1, 4.7.1) are not implemented. TL frames (a control flit with its 0 .. 8 data flits) cross the
// f_* / t_* ports towards the AFU (oc_afu.sv).
//
// Sequence numbers are kept unwrapped internally and masked to 16 bits (DL 3.0 / 4.0) or 12 bits (DL 3.1) on the wire (Tables 5-4, 5-5).
// Fault knobs (svf, armed after svaf slots in the run state, one shot): see the table at the end of the file.
`timescale 1ps/1ps

module oc_dlx #(parameter integer CAT = 2) (   // 0: DL 3.0, 1: DL 3.1, 2: DL 4.0
  input  wire         clk,
  input  wire         en,                       // OCDE: release from reset
  input  wire [2:0]   rx_kind,
  input  wire [5:0]   rx_bn,
  input  wire [63:0]  rx_blk,
  input  wire [511:0] rx_flit,
  output reg  [2:0]   tx_kind,
  output reg  [5:0]   tx_bn,
  output reg  [63:0]  tx_blk,
  output reg  [511:0] tx_flit,
  // frames received (delivered once, in order, one clock)
  output reg          f_valid,
  output reg  [5:0]   f_tmpl,
  output reg  [447:0] f_ctl,
  output reg  [3:0]   f_nd,
  output reg  [4095:0] f_data,
  // frames to send
  input  wire         t_valid,
  input  wire [5:0]   t_tmpl,
  input  wire [447:0] t_ctl,
  input  wire [3:0]   t_nd,
  input  wire [4095:0] t_data,
  output reg          t_take,
  input  wire [7:0]   svf,
  input  wire [31:0]  svaf
);
  localparam [2:0] K_ZERO = 0, K_A = 1, K_B = 2, K_SYNC = 3, K_BLK = 4, K_FLIT = 5, K_SGRP = 6;   // 6: four 16-byte short idle flits (one 64/66 block)
  localparam integer TSLOTS = 400;              // 400 slots = 1.024 us >= 1 us (2.1: A / B for a programmable 1 us .. 16 ms)
  localparam integer DEPTH = 128;               // replay buffer (Table 9-1)
  localparam [35:0] TAPS = (36'd1 << 34) | (36'd1 << 33) | (36'd1 << 30) | (36'd1 << 23) | (36'd1 << 21) | (36'd1 << 20) | (36'd1 << 18)
                         | (36'd1 << 17) | (36'd1 << 16) | (36'd1 << 11) | (36'd1 << 8) | (36'd1 << 5) | (36'd1 << 4) | (36'd1 << 1);
  localparam [15:0] SMASK = (CAT == 1) ? 16'h0FFF : 16'hFFFF;
  localparam [5:0]  VERSION = (CAT == 0) ? 6'd0 : (CAT == 1) ? 6'd9 : 6'd4;
  localparam [15:0] GOOD = (CAT == 0) ? 16'h2F00 : 16'h2C00;      // Tables 2-3, 2-4: x8 capable, all lanes good

  // ---- the 36-bit CRC shift register of Figure 4-1: stage 0 is the feedback, the data bit enters stage 35
  function automatic [35:0] crc_flit(input [35:0] r0, input [511:0] d);
    reg [35:0] r;
    reg fb;
    integer i;
    begin
      r = r0;
      for (i = 0; i < 512; i = i + 1) begin
        fb = r[0];
        r = {1'b0, r[35:1]};
        if (fb) r = r ^ TAPS;
        r[35] = d[i] ^ fb;
      end
      crc_flit = r;
    end
  endfunction

  // DL content (bytes 63:56 = flit bits 511:448): CRC 63:28, ACK 27:23, NACK 20, data stalled 19, short flit next 18, template 17:12, bad data 11:4, run length 3:0
  function automatic [511:0] seal(input [35:0] r0, input [511:0] f);
    reg [35:0] c;
    begin
      c = crc_flit(r0, f & ~(512'hFFFFFFFFF << 476));
      seal = (f & ~(512'hFFFFFFFFF << 476)) | ({476'b0, c} << 476);
    end
  endfunction

  // ---- 16-byte short idle flit (DL 3.1, 4.7.1): the DL content sits in bytes 15:8 (bits 127:64, same layout as the 64-byte flit's bits 511:448); the CRC covers the 128 bits
  function automatic [35:0] crc_short(input [127:0] d);
    reg [35:0] r;
    reg fb;
    integer i;
    begin
      r = 36'd0;
      for (i = 0; i < 128; i = i + 1) begin
        fb = r[0];
        r = {1'b0, r[35:1]};
        if (fb) r = r ^ TAPS;
        r[35] = d[i] ^ fb;
      end
      crc_short = r;
    end
  endfunction

  function automatic [127:0] mk_short(input [4:0] a, input sfn);
    reg [127:0] x;
    begin
      x = 128'b0;
      x[67:64] = 4'hF;                 // data run length x'F' (idle)
      x[91:87] = a;                    // ACK count 27:23
      x[82] = sfn;                     // short flit next (bit 82 of the beat, 4.7.1)
      x[127:92] = crc_short(x);
      mk_short = x;
    end
  endfunction

  // ---- DL 3.1 power management and recalibration (DL 2.0 section 7), device side, +OC_PMP: the host initiates, the device follows. Messages (Table 5-3): 0001 / 0010 / 0011
  // running quarter / half / full width, 1000 / 1001 switch (full to half, half to quarter), 0100 / 0101 wake (quarter to half, half to full), 0110 / 0111 ready.
  // Switch (7.2): the device repeats the host's switch message in one idle flit, sends two slots (5120 ps = one flit at x4 width) of dead cycles (arbitrary content), then the
  // running message of the new width; its receiver ignores the two slots after the host's switch message. Wake (7.1): the device repeats the wake message, sends ready after
  // PM_WAKE slots, follows the host's retraining with two matching deskew markers and sends the running message of the new width. Recalibration (7.3): the device echoes the
  // host's 10 / 11 for RC_CAL slots, then sends 00 until the host is back at 00 / 01.
  localparam integer PM_WAKE = 400, RC_CAL = 100;
  reg pm_en, pm_quick;
  reg [3:0] pm_cur, pm_w, pm_rx_last, pm_run_msg;
  integer pm_state, pm_timer, pm_rx_dead, pm_dead_tx, rc_timer;     // pm_state: 0 idle, 1 switch pending, 2 dead cycles, 3 wake echo, 4 ready
  reg [1:0] rc_state, rc_val, rc_msg;                                // rc_state: 0 idle, 1 calibrating (echo), 2 done (00)
  initial begin
    pm_en = (CAT == 1) && $test$plusargs("OC_PMP");
    pm_quick = 0; pm_cur = 4'd3; pm_w = 0; pm_rx_last = 0; pm_run_msg = 4'd3; pm_state = 0; pm_timer = 0; pm_rx_dead = 0; pm_dead_tx = 0; rc_timer = 0; rc_state = 0; rc_val = 0; rc_msg = 0;
  end
  task automatic pm_rx(input [3:0] code, input [1:0] rc);
    begin
      if (pm_state == 0 && rc_state == 0 && svf != 8'd52) begin          // knob 52 PmEcho: the device does not answer the host's width change
        if (code == 4'd8 || code == 4'd9) begin pm_state = 1; pm_w = code; end
        else if (code == 4'd4 || code == 4'd5) begin pm_state = 3; pm_w = code; pm_timer = 0; end
      end
      if ((code == 4'd8 || code == 4'd9) && pm_rx_last != code) pm_rx_dead = 2;     // the host's dead cycles: the next two flits are ignored
      pm_rx_last = code;
      if (rc_state == 0 && (rc == 2'd2 || rc == 2'd3) && pm_state == 0) begin rc_state = 1; rc_val = rc; rc_timer = 0; end
      else if (rc_state == 2 && (rc == 2'd0 || rc == 2'd1)) rc_state = 0;
    end
  endtask

  reg short_en, in_short, pref, rs_pre_done, short_now, cont;
  reg [4:0] sack;
  initial begin short_en = (CAT == 1) && $test$plusargs("OC_SHORT"); in_short = 0; pref = 0; rs_pre_done = 0; short_now = 0; cont = 0; sack = 0; end

  // ---------------------------------------------------------------- state
  localparam [3:0] S_OFF = 0, S_A = 1, S_B = 2, S_SYNC = 3, S_T1 = 4, S_T2 = 5, S_T3 = 6, S_RUN = 7;
  reg [3:0]  st;
  integer dbg;
  integer fp_tx, fp_rx;                         // forward progress timers (slots)
  localparam integer FP_SLOTS = 16000;          // 41 us: below the 50 us forward progress time of the testbench
  initial begin fp_tx = 0; fp_rx = 0; dbg = 0; if ($test$plusargs("OC_DBG")) dbg = 1; end
  // training receive
  integer    a_cnt, b_cnt;
  reg        seen_a, seen_b, seen_sync, seen_blk, seen_flit;
  integer    desk_run, ts2_cnt, ts3_cnt, ph_blocks, blk_idx;
  reg [23:0] desk_last;
  reg        desk_any;
  reg [5:0]  peer_ver;
  // run state: TX
  reg [527:0] buf_e [0:DEPTH-1];                // {is_ctl, rl[3:0] (ctl), tmpl[5:0], bad[7:0], 8'b0 ..., payload[511:0] (ctl: TL content in [447:0])}
  integer    tx_cnt, ack_ptr, ack_defer, ack_rl;
  integer    tx_rem, tx_unval;
  reg [35:0] tx_crc;
  reg        rpl_act;
  integer    rpl_i;
  reg        rs_act, rs_nack;
  integer    rs_left, rs_total, rs_start, rs_srl;
  reg        rs_init;
  reg        cur_v;
  reg [4095:0] cur_data;
  integer    cur_sent;
  reg        ack_wait;
  // run state: RX
  reg        rx_pending, rx_prev_nack, need_nack, replay_req;
  integer    rx_run, rx_rem, rx_cur, rx_count, owed, rx_n;
  reg [35:0] rx_crc;
  reg [4095:0] rx_acc;
  reg        pend_v;
  reg [5:0]  pend_tmpl;
  reg [447:0] pend_ctl;
  integer    run_slots;
  reg        fired, sent_sync;
  reg [31:0] seq;

  // scratch
  reg [511:0] f, e;
  reg [63:0]  dlc;
  reg [3:0]   rl;
  reg [4:0]   ack5;
  integer     k, d16, tgt, delta, ctl_seq, gained, i;
  reg         ok, take_data, boundary, is_ctl_e, kn;
  reg [15:0]  ackf, startf;
  reg [4:0]   okind;
  integer     room_need;
  integer     nack_dly, rpl_dly, pm_n;
  initial begin nack_dly = 0; rpl_dly = 0; pm_n = 0; end
  reg [63:0]  b64;
  reg [5:0]   bn_v;

  initial begin
    st = S_OFF; tx_kind = K_ZERO; tx_bn = 0; tx_blk = 0; tx_flit = 0; f_valid = 0; t_take = 0;
    f_tmpl = 0; f_ctl = 0; f_nd = 0; f_data = 0;
    a_cnt = 0; b_cnt = 0; seen_a = 0; seen_b = 0; seen_sync = 0; seen_blk = 0; seen_flit = 0;
    desk_run = 0; ts2_cnt = 0; ts3_cnt = 0; ph_blocks = 0; blk_idx = 0; desk_last = 0; desk_any = 0; peer_ver = 0;
    tx_cnt = 0; ack_ptr = 0; ack_defer = 0; ack_rl = 0; tx_rem = 0; tx_unval = 0; tx_crc = 0; rpl_act = 0; rpl_i = 0;
    rs_act = 0; rs_nack = 0; rs_left = 0; rs_total = 0; rs_start = 0; rs_srl = 0; rs_init = 0; cur_v = 0; cur_data = 0; cur_sent = 0; ack_wait = 0;
    rx_pending = 0; rx_prev_nack = 0; need_nack = 0; replay_req = 0; rx_run = 0; rx_rem = 0; rx_cur = 0; rx_count = 0; owed = 0; rx_n = 0; rx_crc = 0; rx_acc = 0;
    pend_v = 0; pend_tmpl = 0; pend_ctl = 0; run_slots = 0; fired = 0;
    for (i = 0; i < DEPTH; i = i + 1) buf_e[i] = 0;
  end

  function automatic [15:0] ack_seq_field(input integer rxc);
    begin
      ack_seq_field = ((CAT == 1) ? rxc : (rxc - 1)) & SMASK;     // 5.2.13, 5.2.17: next required (DL 3.1) / last received (DL 3.0, 4.0)
    end
  endfunction

  // the unwrapped sequence number of a received (masked) number nearest to the reference
  function automatic integer unwrap(input [15:0] v, input integer refn);
    reg [15:0] d;
    begin
      d = (v - refn[15:0]) & SMASK;
      if (d > (SMASK >> 1)) unwrap = refn - ((SMASK + 1) - d); else unwrap = refn + d;
    end
  endfunction

  function automatic [63:0] ts_block(input [1:0] ty, input [15:0] good);   // 1 TS1, 2 TS2, 3 TS3 (Table 2-2): byte 0 = x'4B', fill, good lanes in bytes 7:6
    begin
      case (ty)
        2'd1: ts_block = 64'h4A4A4A4A4A4A4A4B;
        2'd2: ts_block = {good, 8'h45, 8'h45, 8'h45, 8'h45, 8'h45, 8'h4B};
        default: ts_block = {good, 8'h41, 8'h41, 8'h41, 8'h41, 8'h41, 8'h4B};
      endcase
    end
  endfunction

  function automatic [63:0] desk_block(input dummy);   // Tables 2-5, 2-6: bytes 7:5 = configuration, bytes 4:1 = x'1E', byte 0 = x'4B'
    reg [7:0] b0, b1, b2;
    begin
      b0 = 8'h02;                                    // x8 capable
      b1 = {1'b1, 1'b0, VERSION};                    // half width capable, version number
      b2 = (CAT == 1) ? 8'h20 : ((CAT == 0 || CAT == 2) ? 8'h80 : 8'h00);   // DL 3.1: power management capable; DL 3.0 / 4.0: transmit lanes as FPGA (device side)
      if (svf == 8'd31) b2 = b2 | 8'h0A;                                       // knob 31 DeskewFields: lane number 10
      if (svf == 8'd35) b1 = {1'b1, 1'b0, (CAT == 0) ? 6'd9 : (CAT == 1) ? 6'd0 : 6'd8};   // knob 35 Version: a version the host's does not interoperate with (the device goes on to TS2)
      desk_block = {b2, b1, b0, 8'h1E, 8'h1E, 8'h1E, 8'h1E, 8'h4B};
    end
  endfunction

  // version interoperability (Tables 8-1, 8-2): the host's version is in the deskew marker the device receives. Versions 0 .. 6 and 8 .. 10 exist; a pair the table
  // marks "not supported" does not train.
  function automatic ver_ok(input [5:0] hv);
    begin
      case (hv)
        6'd0:  ver_ok = !(VERSION == 3 || VERSION >= 8);
        6'd4, 6'd5: ver_ok = (VERSION != 8);
        6'd6:  ver_ok = 1'b1;
        6'd9:  ver_ok = !(VERSION <= 2);
        default: ver_ok = 1'b0;
      endcase
    end
  endfunction

  // delivery queue towards the AFU (a validated frame, one per clock)
  reg [5:0]    dq_tmpl [0:7];
  reg [447:0]  dq_ctl  [0:7];
  reg [3:0]    dq_nd   [0:7];
  reg [4095:0] dq_data [0:7];
  integer      dq_h, dq_t;
  initial begin dq_h = 0; dq_t = 0; end
  task automatic dq_push(input [5:0] tm, input [447:0] c, input [3:0] n, input [4095:0] d);
    begin
      dq_tmpl[dq_t % 8] = tm; dq_ctl[dq_t % 8] = c; dq_nd[dq_t % 8] = n; dq_data[dq_t % 8] = d; dq_t = dq_t + 1;
    end
  endtask

  // retraining (7.1, 9): the link goes back to TS1; the replay buffer, the sequence numbers and the frame being sent stay, the receiver forgets a replay in progress
  task automatic do_retrain;
    begin
      st = S_T1; blk_idx = 0; ph_blocks = 0; desk_run = 0; desk_any = 0; ts2_cnt = 0; ts3_cnt = 0; seen_flit = 0;
      rpl_act = 0; rs_act = 0; tx_rem = 0; tx_unval = 0; tx_crc = 0;
      ack_ptr = ack_ptr + ack_defer; ack_defer = 0; need_nack = 0; replay_req = 0; rx_pending = 0; rx_prev_nack = 0; rx_run = 0; rx_rem = 0; rx_n = 0; rx_crc = 0;
      fp_tx = 0; fp_rx = 0;
      pm_rx_dead = 0; pm_dead_tx = 0;
      if (pm_en && pm_state != 4) begin pm_cur = 4'd3; pm_state = 0; rc_state = 0; pm_quick = 0; end      // an unexpected retrain brings all lanes up at full width (7)
    end
  endtask

  // ack_rl: the run length of the last acknowledged control flit, brought up to date from the entries the acknowledge pointer has passed
  integer ap_seen;
  initial ap_seen = 0;
  task automatic scan_ack;
    begin
      while (ap_seen < ack_ptr) begin
        if (buf_e[ap_seen % DEPTH][527]) ack_rl = buf_e[ap_seen % DEPTH][526:523];
        ap_seen = ap_seen + 1;
      end
    end
  endtask

  // ---------------------------------------------------------------- one slot
  always @(posedge clk) begin
    t_take <= 1'b0;
    f_valid <= 1'b0;
    if (!en) begin
      st = S_OFF;
      tx_kind <= K_ZERO;
    end else begin
      if (st == S_OFF) st = S_A;
      if (st == S_RUN) begin
        run_slots = run_slots + 1;
        // 9: TL flits stay unacknowledged, or the receiver stays in replay pending, for too long: retrain
        if (tx_cnt > ack_ptr + ack_defer) fp_tx = fp_tx + 1; else fp_tx = 0;
        if (rx_pending) fp_rx = fp_rx + 1; else fp_rx = 0;
        if ((fp_tx > FP_SLOTS || fp_rx > FP_SLOTS) && svf != 8'd27) do_retrain;      // knob 27 FwdProgress: the forward progress retrain never happens
      end
      if (st == S_RUN && dbg && (run_slots % 1000) == 999) $display("DLX run=%0d tx_rem=%0d unval=%0d rs=%0d nack=%0d rpl=%0d req=%0d need=%0d pend=%0d cur=%0d txc=%0d ackp=%0d defer=%0d ackrl=%0d wait=%0d tv=%0d rxcount=%0d", run_slots, tx_rem, tx_unval, rs_act, rs_nack, rpl_act, replay_req, need_nack, rx_pending, cur_v, tx_cnt, ack_ptr, ack_defer, ack_rl, ack_wait, t_valid, rx_count);
      if (ack_wait && !t_valid) ack_wait = 0;

      // ============================================================ receive
      case (rx_kind)
        K_A:    begin seen_a = 1; a_cnt = a_cnt + 1; end
        K_B:    begin seen_b = 1; b_cnt = b_cnt + 1; end
        K_SYNC: seen_sync = 1;
        K_BLK: begin
          seen_blk = 1;
          if (st == S_RUN && rx_blk == ts_block(2'd1, 16'h0) && !(svf == 8'd27 && rx_pending)) begin
            // 7.1: TS1 blocks while running mean the remote retrains; the reference follows into training
            do_retrain;
          end
          if (rx_blk[7:0] == 8'h4B) begin
            if (rx_blk[39:8] == 32'h1E1E1E1E) begin
              if (desk_any && desk_last == rx_blk[63:40]) desk_run = desk_run + 1; else begin desk_run = 1; desk_last = rx_blk[63:40]; end
              desk_any = 1; peer_ver = rx_blk[53:48];
            end else if (rx_blk[63:8] == 56'h4A4A4A4A4A4A4A) begin ts2_cnt = 0; ts3_cnt = 0; end
            else if (rx_blk[47:8] == 40'h4545454545) ts2_cnt = ts2_cnt + 1;
            else if (rx_blk[47:8] == 40'h4141414141) ts3_cnt = ts3_cnt + 1;
          end
        end
        K_FLIT: begin
          if (st == S_RUN && pm_rx_dead > 0) begin
            pm_rx_dead = pm_rx_dead - 1;                        // the remote's dead cycles (7.2): arbitrary content, ignored
          end else if (st == S_RUN) begin
            // ---- 6, Figure 6-1: a replay flit with good CRC first
            f = rx_flit;
            okind = f[451:448];
            if (pm_en && (okind == 4'hF || okind == 4'hA) && crc_flit(36'd0, f) == 36'd0) pm_rx((okind == 4'hF) ? f[459:456] : f[447:444], f[470:469]);
            if (okind == 4'hA && crc_flit(36'd0, f) == 36'd0) begin
              ackf = f[431:416] & SMASK;                          // bytes 53:52: acknowledge sequence number
              startf = f[447:432] & SMASK;                        // bytes 55:54: starting sequence number
              // acknowledge sequence number -> acknowledge pointer
              tgt = (CAT == 1) ? ackf : ((ackf + 1) & SMASK);
              delta = (tgt - (ack_ptr + ack_defer)) & SMASK;
              if (delta <= (tx_cnt - ack_ptr - ack_defer) && delta > 0) begin
                ack_defer = ack_defer + delta;
                if (!(rpl_act || (rs_act && !rs_nack))) begin ack_ptr = ack_ptr + ack_defer; ack_defer = 0; end   // flushed below with the ACK-count code path
              end
              if (f[468]) begin                                   // NACK (bit 20 of the DL content)
                if (!rx_prev_nack) replay_req = 1;
              end
              rx_prev_nack = f[468];
              ok = !rx_pending;
              if (rx_pending) begin
                if (f[468]) rx_run = 0;
                else begin
                  rx_run = rx_run + 1;
                  if (rx_run >= 9) begin rx_pending = 0; need_nack = 0; ok = 1; end
                end
              end
              if (ok) begin
                d16 = unwrap(startf, rx_count);
                rx_cur = d16;
                rx_rem = f[455:452];                              // previous command run length
                if (rx_rem > 8) rx_rem = 8;
                rx_n = 0; rx_crc = 0;
              end
            end else begin
              rx_prev_nack = 0;
              if (rx_pending) rx_run = 0;
              else if (rx_rem > 0) begin
                rx_acc[rx_n*512 +: 512] = f; rx_n = rx_n + 1; rx_rem = rx_rem - 1;
                rx_crc = crc_flit(rx_crc, f);
              end else begin
                ok = (okind <= 4'd8) ? (crc_flit(rx_crc, f) == 36'd0) : (crc_flit(36'd0, f) == 36'd0);
                if (!ok) begin
                  rx_pending = 1; rx_run = 0; need_nack = 1; rx_n = 0; rx_crc = 0; rx_rem = 0;
                end else begin
                  ack5 = f[475:471];
                  if (okind <= 4'd8 || okind == 4'hF) begin
                    k = ack5;
                    k = (k > (tx_cnt - ack_ptr - ack_defer)) ? (tx_cnt - ack_ptr - ack_defer) : k;
                    if (k > 0) begin
                      ack_defer = ack_defer + k;
                      if (!(rpl_act || (rs_act && !rs_nack))) begin ack_ptr = ack_ptr + ack_defer; ack_defer = 0; end
                    end
                  end
                  if (okind == 4'hF) begin
                    if (!f[467] && f[455:452] > 0 && f[455:452] <= 8) rx_rem = f[455:452];   // stalled data run length (5.1.6)
                  end else if (okind <= 4'd8) begin
                    ctl_seq = rx_cur + rx_n;
                    if (ctl_seq + 1 > rx_count) begin
                      gained = ctl_seq + 1 - rx_count;
                      rx_count = ctl_seq + 1;
                      owed = owed + gained;
                      if (pend_v) begin dq_push(pend_tmpl, pend_ctl, rx_n[3:0], rx_acc); pend_v = 0; end
                      if (okind == 4'd0) begin
                        dq_push(f[465:460], f[447:0], 4'd0, 4096'b0);
                      end else begin
                        pend_v = 1; pend_tmpl = f[465:460]; pend_ctl = f[447:0];
                      end
                    end
                    rx_cur = ctl_seq + 1; rx_n = 0; rx_crc = 0; rx_rem = okind;
                  end
                end
              end
            end
          end else begin
            seen_flit = 1;
          end
        end
        default: ;
      endcase
      scan_ack;
      // ============================================================ transmit
      tx_kind <= K_ZERO;
      case (st)
        S_A: begin
          if (seen_b || seen_sync || seen_blk || seen_flit || a_cnt >= ((svf == 8'd29) ? 20 : TSLOTS)) begin
            st = S_B;
            if (svf == 8'd28 && !fired) begin st = S_SYNC; fired = 1; end                                          // knob 28 TrOrder: B is skipped (A, then sync)
          end else tx_kind <= K_A;
        end
        default: ;
      endcase
      if (st == S_B) begin
        if (seen_sync || seen_blk || seen_flit || b_cnt >= TSLOTS) st = S_SYNC;
        else begin
          tx_kind <= K_B; tx_bn <= 6'd32;
          if (svf == 8'd8 && !fired) begin tx_bn <= 6'd49; fired = 1; end         // knob 8 PatB
        end
      end
      sent_sync = 0;
      if (st == S_SYNC) begin
        tx_kind <= K_SYNC; st = S_T1; blk_idx = 0; ph_blocks = 0; sent_sync = 1;
        if (svf == 8'd30 && !fired) begin st = S_SYNC; fired = 1; end                                              // knob 30 Sync: the sync pattern is sent twice
      end else if (st == S_T1 || st == S_T2 || st == S_T3) begin
        if (st == S_T1 && desk_run >= ((svf == 8'd32) ? 1 : (pm_quick ? 2 : 8)) && ver_ok(peer_ver) && ph_blocks >= 1) begin st = S_T2; ph_blocks = 0; end
        if (st == S_T2 && (ts2_cnt >= ((svf == 8'd33) ? 1 : 8) || ts3_cnt >= 8) && ph_blocks >= 1) begin st = S_T3; ph_blocks = 0; end
        if (st == S_T3 && (ts3_cnt >= ((svf == 8'd34) ? 1 : 8) || seen_flit) && ph_blocks >= 1) begin
          st = S_RUN; run_slots = 0; fired = 0; fp_tx = 0; fp_rx = 0;
          // the initial replay sequence (after a retrain the buffer is resent from the acknowledge pointer)
          ack_ptr = ack_ptr + ack_defer; ack_defer = 0; scan_ack;
          pm_quick = 0; if (pm_en && pm_state == 4) begin pm_cur = (pm_w == 4'd5) ? 4'd3 : 4'd2; pm_state = 0; end
          rs_act = 1; rs_nack = 0; rs_init = 1; rs_left = 9; rs_total = 9; rs_start = ack_ptr; rs_srl = ack_rl; rpl_act = 0;
        end
      end
      if (!sent_sync && (st == S_T1 || st == S_T2 || st == S_T3)) begin
        tx_kind <= K_BLK;
        if ((blk_idx % 32) == 0 && !(svf == 8'd10 && blk_idx == 32 && !fired)) b64 = desk_block(1'b0);            // every 32nd block is a deskew marker (2.4)
        else begin
          if ((blk_idx % 32) == 0) fired = 1;                                                                     // knob 10 Deskew: the marker is left out once
          ph_blocks = ph_blocks + 1;
          if (st == S_T1) begin
            b64 = ts_block(2'd1, 16'h0);
            if (svf == 8'd9 && !fired && blk_idx > 40) begin b64 = b64 ^ 64'h0000000000FF0000; fired = 1; end       // knob 9 TsFormat
          end else if (st == S_T2) begin
            b64 = ts_block(2'd2, GOOD);
            if (svf == 8'd11 && !fired) begin b64 = ts_block(2'd2, GOOD | 16'h3000); fired = 1; end                // knob 11 GoodLane: x8 and x4 OL both set
          end else b64 = ts_block(2'd3, GOOD);
        end
        tx_blk <= b64;
        blk_idx = blk_idx + 1;
      end

      if (st == S_RUN) begin
        // ---- stream starts at a frame boundary
        boundary = (tx_rem == 0) && (tx_unval == 0);
        if (svf == 8'd25 && !fired && run_slots > svaf && !rx_pending && !need_nack) begin need_nack = 1; fired = 1; end   // knob 25 NackSpurious: a NACK without a CRC error
        if (svf == 8'd24 && need_nack && !fired) begin nack_dly = nack_dly + 1; if (nack_dly > 40) fired = 1; end         // knob 24 NackStart: the NACK sequence starts late
        if (svf == 8'd26 && replay_req && !fired) begin rpl_dly = rpl_dly + 1; if (rpl_dly > 60) fired = 1; end           // knob 26 ReplayAnswer: the answer starts late
        if (!rs_act && boundary) begin
          if (need_nack && !(svf == 8'd24 && !fired)) begin
            rs_act = 1; rs_nack = 1; rs_init = 0; rs_left = (svf == 8'd3 && !fired && run_slots > svaf) ? 8 : 9; rs_total = rs_left;
            rs_start = rpl_act ? rpl_i : tx_cnt; rs_srl = tx_rem; need_nack = 0;
            if (svf == 8'd3) fired = 1;
          end else if (replay_req && !(svf == 8'd26 && !fired)) begin
            // 5.2.12: replay sequence without NACK, starting at the acknowledge pointer
            ack_ptr = ack_ptr + ack_defer; ack_defer = 0; scan_ack;
            rs_act = 1; rs_nack = 0; rs_init = 0; rs_left = 9; rs_total = 9; rs_start = ack_ptr; rs_srl = ack_rl; replay_req = 0; rpl_act = 0;
            if (dbg) $display("DLX replay stream (no NACK) start=%0d srl=%0d run_slots=%0d fired=%0d", rs_start, rs_srl, run_slots, fired);
          end
        end
        if (!rs_act) rs_pre_done = 0;
        // ---- short idle flits (4.7.1): an idle chain of groups of four 16-byte flits, and before every replay sequence but the initial one a 64-byte idle flit with short flit next
        // set, then three short idles with it set and one with it clear
        short_now = 0;
        sack = (owed > 31) ? 5'd31 : owed[4:0];
        if (pm_en) begin
          if (pm_state == 3) begin pm_timer = pm_timer + 1; if (pm_timer >= PM_WAKE) begin pm_state = 4; pm_quick = 1; end end
          if (rc_state == 1) begin rc_timer = rc_timer + 1; if (rc_timer >= RC_CAL) rc_state = 2; end
          rc_msg = (rc_state == 1) ? rc_val : 2'd0;
          pm_run_msg = (pm_state == 3) ? pm_w : (pm_state == 4) ? (pm_w + 4'd2) : pm_cur;
          if (svf == 8'd51 && !fired && run_slots > svaf && pm_state == 0) begin pm_state = 1; pm_w = 4'd8; fired = 1; end    // knob 51 PmInit: the device starts a width change itself
          if (pm_dead_tx > 0) begin
            tx_flit <= {16{32'hDEADBEEF ^ run_slots}}; tx_kind <= K_FLIT;     // dead cycles: arbitrary content (not a valid flit)
            pm_dead_tx = pm_dead_tx - 1;
            if (pm_dead_tx == 0) begin pm_cur = (pm_w == 4'd8) ? 4'd2 : 4'd1; pm_state = 0; end
            short_now = 1;
          end
        end
        if (short_now) begin
        end else if (short_en && in_short) begin
          cont = !pref && !(t_valid && !ack_wait && (tx_cnt - ack_ptr + t_nd + 2 <= DEPTH)) && !rs_act && !rpl_act && !need_nack && !replay_req && tx_rem == 0 && tx_unval == 0;
          tx_flit <= {mk_short(5'd0, pref ? 1'b0 : cont), mk_short(5'd0, 1'b1), mk_short(5'd0, 1'b1), mk_short(sack, 1'b1)};
          tx_kind <= K_SGRP; owed = owed - sack;
          if (pref) rs_pre_done = 1;
          in_short = cont; pref = 0; short_now = 1;
        end else if (short_en && rs_act && !rs_init && !rs_pre_done) begin
          if (svf == 8'd49 && !fired && run_slots > svaf) begin rs_pre_done = 1; fired = 1; end              // knob 49 ShortPrefix: this replay sequence has no short idle prefix (and no new idle chain starts, so the flit before it is a 64-byte flit)
          else begin
            f = 512'b0; f[451:448] = 4'hF; f[475:471] = sack; f[466] = 1'b1; f = seal(36'd0, f); owed = owed - sack;
            tx_flit <= f; tx_kind <= K_FLIT; in_short = 1; pref = 1; short_now = 1;
          end
        end
        if (!short_now) begin
        if (rs_act) begin
          // ---- replay flit (5.2, 9)
          f = 512'b0;
          startf = rs_start & SMASK;
          if (!rs_nack && svf == 8'd4 && !fired && !rs_init && run_slots > svaf && rs_left == 2) begin startf = (startf + 1) & SMASK; fired = 1; end   // knob 4 ReplayLast
          if (!rs_nack && svf == 8'd5 && !fired && !rs_init && run_slots > svaf && rs_left <= 2) begin startf = (startf + 1) & SMASK; if (rs_left == 1) fired = 1; end    // knob 5 ReplayStartSeq (the last two flits: the last one is the one OC-DL-9 checks)
          ackf = ack_seq_field(rx_count);
          if (svf == 8'd6 && !fired && rs_init) begin ackf = (ackf + 1) & SMASK; fired = 1; end                                                          // knob 6 AckSeq (first flit of the initial sequence)
          owed = 0;                                       // the acknowledge sequence number covers everything received so far
          f[431:416] = ackf;                              // bytes 53:52
          f[447:432] = startf;                            // bytes 55:54
          if (pm_en) begin f[447:444] = pm_run_msg; f[470:469] = rc_msg; end
          f[451:448] = 4'hA;
          f[455:452] = rs_srl[3:0];
          if (svf == 8'd21 && rs_init && rs_srl < 8) f[455:452] = rs_srl[3:0] + 4'd1;                            // knob 21 PrevRunLen: announces a data flit that does not follow
          f[468] = rs_nack;
          f = seal(36'd0, f);
          tx_kind <= K_FLIT; tx_flit <= f;
          rs_left = rs_left - 1;
          if (rs_left == 0) begin
            rs_act = 0; rs_pre_done = 0;
            if (!rs_nack) begin
              tx_unval = 0; tx_crc = 0; tx_rem = ack_rl;
              if (tx_cnt > ack_ptr) begin rpl_act = 1; rpl_i = ack_ptr; end
              else begin ack_ptr = ack_ptr + ack_defer; ack_defer = 0; tx_rem = 0; end
            end
          end
        end else begin
          ack5 = (owed > 31) ? 5'd31 : owed[4:0];
          if (svf == 8'd22 && run_slots > svaf && run_slots < svaf + 150) ack5 = 5'd0;                           // knob 22 AckLate: acknowledgements are held back
          take_data = 0;
          // ---- a TL flit (replayed or new) or an idle flit
          if (rpl_act) begin
            e = buf_e[rpl_i % DEPTH][511:0];
            is_ctl_e = buf_e[rpl_i % DEPTH][527];
            if (is_ctl_e) begin
              rl = buf_e[rpl_i % DEPTH][526:523];
              f = {64'b0, e[447:0]};
              f[475:471] = ack5;
              if (pm_en) f[470:469] = rc_msg;
              f[465:460] = buf_e[rpl_i % DEPTH][522:517];
              f[459:452] = buf_e[rpl_i % DEPTH][516:509];
              f[451:448] = rl;
              f = seal(tx_crc, f);
              tx_flit <= f; tx_kind <= K_FLIT; owed = owed - ack5; tx_rem = rl; tx_unval = 0; tx_crc = 0;
            end else begin
              if (svf == 8'd23 && !fired && run_slots > svaf) begin e[7:0] = e[7:0] ^ 8'h5A; fired = 1; end        // knob 23 ReplayData: a replayed data flit differs from the original (CRC stays valid)
              tx_flit <= e; tx_kind <= K_FLIT;
              if (tx_rem > 0) tx_rem = tx_rem - 1;
              tx_unval = tx_unval + 1; tx_crc = crc_flit(tx_crc, e);
            end
            rpl_i = rpl_i + 1;
            if (rpl_i >= tx_cnt) begin rpl_act = 0; ack_ptr = ack_ptr + ack_defer; ack_defer = 0; end
          end else if (svf == 8'd18 && !fired && run_slots > svaf && tx_rem > 0 && cur_v && cur_sent == 0) begin
            // knob 18 Frame: an idle flit inside the data run of a frame
            fired = 1;
            f = 512'b0; f[451:448] = 4'hF; f[475:471] = ack5; f = seal(36'd0, f); owed = owed - ack5;
            tx_flit <= f; tx_kind <= K_FLIT;
          end else if (tx_rem > 0 && cur_v) begin
            // data flit of the current frame
            e = cur_data[cur_sent*512 +: 512];
            cur_sent = cur_sent + 1;
            buf_e[tx_cnt % DEPTH] = {1'b0, 15'b0, e};
            buf_e[tx_cnt % DEPTH][527] = 1'b0;
            buf_e[tx_cnt % DEPTH][511:0] = e;
            tx_cnt = tx_cnt + 1;
            tx_rem = tx_rem - 1; tx_unval = tx_unval + 1; tx_crc = crc_flit(tx_crc, e);
            tx_flit <= e; tx_kind <= K_FLIT;
          end else begin
            room_need = t_nd + 2;
            if (!ack_wait && t_valid && (tx_cnt - ack_ptr + room_need <= DEPTH)) begin
              // new frame from the AFU
              rl = t_nd;
              f = {64'b0, t_ctl};
              f[475:471] = ack5;
              if (pm_en) f[470:469] = rc_msg;
              f[465:460] = t_tmpl;
              f[459:452] = 8'h00;
              f[451:448] = rl;
              if (svf == 8'd19 && !fired && run_slots > svaf && rl > 0) begin f[467] = 1'b1; fired = 1; end      // knob 19 Stall: data stalled set, the next flit is not a DL-to-DL flit
              f = seal(tx_crc, f);
              buf_e[tx_cnt % DEPTH] = 0;
              buf_e[tx_cnt % DEPTH][527] = 1'b1;
              buf_e[tx_cnt % DEPTH][526:523] = rl;
              buf_e[tx_cnt % DEPTH][522:517] = t_tmpl;
              buf_e[tx_cnt % DEPTH][516:509] = 8'h00;
              buf_e[tx_cnt % DEPTH][447:0] = t_ctl;
              tx_cnt = tx_cnt + 1;
              cur_data = t_data; cur_sent = 0; cur_v = 1;
              owed = owed - ack5; tx_rem = rl; tx_unval = 0; tx_crc = 0;
              if (svf == 8'd1 && !fired && run_slots > svaf) begin f[500] = ~f[500]; fired = 1; end        // knob 1 Crc: a bit of the DL content flips after sealing
              tx_flit <= f; tx_kind <= K_FLIT;
              t_take <= 1; ack_wait = 1;
            end else if (tx_unval > 0 && (tx_cnt - ack_ptr + 2 <= DEPTH)) begin
              // data flits sent and no frame to follow: a null control flit validates them (3, 4.1)
              f = 512'b0;
              f[475:471] = ack5;
              if (pm_en) f[470:469] = rc_msg;
              f = seal(tx_crc, f);
              buf_e[tx_cnt % DEPTH] = 0;
              buf_e[tx_cnt % DEPTH][527] = 1'b1;
              tx_cnt = tx_cnt + 1;
              owed = owed - ack5; tx_unval = 0; tx_crc = 0; tx_rem = 0; cur_v = 0;
              tx_flit <= f; tx_kind <= K_FLIT;
            end else begin
              // DL idle flit (run length x'F')
              f = 512'b0;
              f[451:448] = 4'hF;
              f[475:471] = ack5;
              if (pm_en) begin
                f[470:469] = rc_msg;
                f[459:456] = pm_run_msg;
                if (pm_state == 1) begin
                  f[459:456] = pm_w;                            // the switch message goes out in one idle flit
                  pm_state = 2;
                  pm_dead_tx = (svf == 8'd50 && !fired && run_slots > svaf) ? 0 : 2;     // knob 50 PmDead: no dead cycles
                  if (pm_dead_tx == 0) begin fired = 1; pm_cur = (pm_w == 4'd8) ? 4'd2 : 4'd1; pm_state = 0; end
                end
              end
              if (short_en && !(svf == 8'd49 && run_slots > svaf)) begin f[466] = 1'b1; in_short = 1; pref = 0; end
              if (svf == 8'd20 && !fired && run_slots > svaf) begin f[466] = 1'b1; fired = 1; end                  // knob 20 ShortFlit: short flit next while short idle flits are not enabled
              if (svf == 8'd36 && !fired && run_slots > svaf) begin f[459:456] = 4'hA; fired = 1; end              // knob 36 PmCode: a reserved power management message (DL 3.1)
              if (svf == 8'd37 && run_slots > svaf && pm_n < 2) begin f[459:456] = (pm_n == 0) ? 4'd1 : 4'd7; pm_n = pm_n + 1; end   // knob 37 PmSeq: message 1 followed by 7 (needs +OC_PM=1)
              if (svf == 8'd38 && !fired && run_slots > svaf) begin f[470:469] = 2'b01; fired = 1; end             // knob 38 Recal: Recal Info the host does not send (DL 3.1)
              if (svf == 8'd7 && !fired && run_slots > svaf && owed == 0) begin f[475:471] = 5'd1; fired = 1; end   // knob 7 AckOver: acknowledges a flit never received
              if (svf == 8'd2 && !fired && run_slots > svaf) begin f[451:448] = 4'hB; f[475:471] = 5'd0; ack5 = 5'd0; fired = 1; end                // knob 2 RunLen: reserved run length x'B'
              f = seal(36'd0, f);
              owed = owed - ack5;
              tx_flit <= f; tx_kind <= K_FLIT;
            end
          end
        end
        end   // !short_now
        scan_ack;
        if (dq_h != dq_t) begin
          f_valid <= 1; f_tmpl <= dq_tmpl[dq_h % 8]; f_ctl <= dq_ctl[dq_h % 8]; f_nd <= dq_nd[dq_h % 8]; f_data <= dq_data[dq_h % 8]; dq_h = dq_h + 1;
        end
      end
    end
  end

endmodule
// Fault knobs (svf, 1 shot, armed svaf slots after the run state starts; each breaks exactly one OC-DL rule; the replay related ones need a wire error in the run to trigger):
//  1 Crc (OC-DL-1) 2 RunLen (OC-DL-2) 3 ReplayMin (OC-DL-7) 4 ReplayLast (OC-DL-8) 5 ReplayStartSeq (OC-DL-9) 6 AckSeq (OC-DL-13) 7 AckOver (OC-DL-11) 8 PatB (OC-DL-21)
//  9 TsFormat (OC-DL-24) 10 Deskew (OC-DL-25) 11 GoodLane (OC-DL-30)
//  18 Frame (OC-DL-3) 19 Stall (OC-DL-4) 20 ShortFlit (OC-DL-5) 21 PrevRunLen (OC-DL-10) 22 AckLate (OC-DL-12) 23 ReplayData (OC-DL-14, needs a wire error) 24 NackStart (OC-DL-15, host -> device wire error)
//  25 NackSpurious (OC-DL-16) 26 ReplayAnswer (OC-DL-17, device -> host wire error) 28 TrOrder (OC-DL-20) 29 PatTime (OC-DL-22) 30 Sync (OC-DL-23) 31 DeskewFields (OC-DL-26) 32 Ts1Exit (OC-DL-27)
//  27 FwdProgress (OC-DL-18, +OC_HIT_H=45..75: the burst keeps the receiver in replay pending; the device neither retrains nor follows the host's retrain) 33 Ts2Exit (OC-DL-28) 34 Ts3Exit (OC-DL-29) 35 Version (OC-DL-31) 36 PmCode (OC-DL-32) 37 PmSeq (OC-DL-33, +OC_PM=1) 38 Recal (OC-DL-34); 32..35, 28..31 act from the start of training (svaf unused)
