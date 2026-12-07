// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// SystemVerilog reference MAC + reconciliation sublayer at the XGMII (64-bit columns, 156.25 MHz, eight lanes): the partner the Rust models are checked against.
// Behavioural (per column, a lane loop), written from IEEE 802.3-2022: frame format and FCS (Clause 3), interpacket gap 96 bit times = 12 octets (4.4.2), the Reconciliation
// Sublayer of Clause 46 (Start only on the first lane of a 32-bit transfer, Terminate on any lane, Idle 0x07; the Deficit Idle Count of 46.3.1.4 when DIC = 1) and the
// MAC Control PAUSE (Annex 31B) and PFC (Annex 31D) receive operation: a valid PAUSE / PFC frame inhibits the transmission of data frames.
//
// It sends the frames of the schedule (tools/eth/sched.txt) of its station STA (0: A, 1: B) and receives the other station's frames (checking the FCS, honouring PAUSE / PFC).
// Time base: one column is 64 octet times (8 octets x 800 ps = 6.4 ns), a pause quantum (512 bit times) is 64 octets = 8 columns.
`timescale 1ps/1ps

module eth_mac #(
  parameter integer STA = 0,
  parameter integer PTPK = 0,         // 1: the PTP schedule (sections [PA] / [PB] of tools/eth/sched.txt)
  parameter integer PDK = 0,          // 1: the peer delay schedule (sections [DA] / [DB]): A requests, B responds (+PDM: one-step, two-step Option A / B); A reports the meanLinkDelay it computes
  parameter integer DIC = 0,          // 1: align Start by inserting / deleting idles with the Deficit Idle Count (46.3.1.4 method 2); 0: always insert idles (method 1)
  parameter integer START_DELAY = 40  // columns of idle before the first frame
) (
  input  logic        clk,
  input  logic        rst_n,
  input  logic [7:0]  fault,
  output logic [63:0] tx_d,
  output logic [7:0]  tx_c,
  input  logic [63:0] rx_d,
  input  logic [7:0]  rx_c,
  output logic        done,
  output logic [31:0] sent,
  output logic [31:0] rcvd,
  output logic [31:0] rx_bad,
  output logic [31:0] held,
  output logic [63:0] mld,
  output logic [31:0] mld_n
);
  `include "eth_sched.svh"
  `include "eth_frame.svh"

  // transmit state
  integer st;                 // 0 idle (waiting to start), 1 in frame
  integer nxt;                // index of the next frame
  integer pos;                // octet position in the frame being sent (0: Start)
  integer ifg;                // octets since (and including) the last Terminate
  integer dic;                // deficit idle count (0..3)
  integer cyc;                // columns since reset
  integer armed;              // a frame is built in fb[]
  integer need_gap;           // extra gap octets of the armed frame
  reg [63:0] d;
  reg [7:0] c;
  integer l, oct;
  integer min_ifg;
  reg can;
  reg paused;
  // PAUSE / PFC state (in octet times: octet counter oct = cyc * 8 + lane)
  integer pause_end;
  integer pfc_end [0:7];
  integer held_n;
  // receive state
  integer rin, rn, k;
  reg [7:0] rb [0:2175];
  reg [31:0] rc;
  reg [7:0] b;
  reg ctl;
  integer rlt, ropc;
  longint unsigned rx_t0;
  // the requester's side of the peer delay mechanism (11.4.2 d): t4, the response fields, the turnaround the messages tell
  longint unsigned pd_t4;
  longint signed pd_turn, pd_corr_r, pd_corr_f, pd_rec_ps, pd_org_ps, pd_m;
  reg pd_two, pd_rec_set, pd_done;

  // a correctionField (ns x 2^16) in ps, rounded to the nearest
  function automatic longint signed corr_ps(input longint signed c);
    begin
      if (c >= 0) corr_ps = (c * 1000 + 32768) / 65536;
      else corr_ps = -(((-c) * 1000 + 32768) / 65536);
    end
  endfunction

  initial begin
    sched_load(PDK != 0 ? 5 + STA : (PTPK != 0 ? 2 + STA : STA));
    mld = 64'd0; mld_n = 32'd0; pd_t4 = 0; pd_turn = 0; pd_two = 1'b0; pd_rec_set = 1'b0; pd_rec_ps = 0; pd_corr_r = 0;
    st = 0; nxt = 0; pos = 0; ifg = 100; dic = 0; cyc = 0; armed = 0; need_gap = 0;
    pause_end = 0; held_n = 0; rin = 0; rn = 0; job_valid = 1'b0; sync_ts = 0; job_ts = 0; rj_ts = 0; job_seq = 0; job_port = 0; rx_t0 = 0;
    for (k = 0; k < 8; k = k + 1) pfc_end[k] = 0;
    done = 1'b0; sent = 0; rcvd = 0; rx_bad = 0; held = 0;
    tx_d = 64'h0707070707070707; tx_c = 8'hFF;
  end

  always @(posedge clk) begin
    if (!rst_n) begin
      tx_d <= 64'h0707070707070707;
      tx_c <= 8'hFF;
    end else begin
      d = 64'h0707070707070707;
      c = 8'hFF;
      for (l = 0; l < 8; l = l + 1) begin
        oct = cyc * 8 + l;
        // ---- receive: assemble the frame, check the FCS, honour PAUSE / PFC
        b = rx_d[8 * l +: 8];
        ctl = rx_c[l];
        if (!rin) begin
          if (ctl && b == 8'hFB) begin rin = 1; rn = 0; rx_t0 = $time + l * 800; end
        end else if (ctl) begin
          if (b == 8'hFD && rn >= 7 + 64) begin
            rc = 32'hFFFFFFFF;
            for (k = 7; k < rn; k = k + 1) rc = crc_upd(rc, rb[k]);
            if (rc == 32'hDEBB20E3) begin
              rcvd = rcvd + 1;
              rlt = {rb[7 + 12], rb[7 + 13]};
              ropc = {rb[7 + 14], rb[7 + 15]};
              // a PTP Delay_Req (messageType 1): note its sequenceId, source port identity and the time its timestamp point (the octet after the SFD) passed here
              // a peer delay response at the requester: t4 is the timestamp point of the Pdelay_Resp; one-step, the turnaround is its correctionField; two-step, the Follow_Up completes it
              if (PDK != 0 && STA == 0 && rlt == 16'h88F7 && ((rb[21] & 8'h0F) == 8'h03 || (rb[21] & 8'h0F) == 8'h0A)) begin
                pd_done = 1'b0;
                if ((rb[21] & 8'h0F) == 8'h03) begin
                  pd_t4 = rx_t0 + 8 * 800;
                  pd_two = (rb[27] >> 1) & 1;
                  pd_corr_r = {rb[29], rb[30], rb[31], rb[32], rb[33], rb[34], rb[35], rb[36]};
                  pd_rec_ps = ({rb[55], rb[56], rb[57], rb[58], rb[59], rb[60]} * 64'd1000000000000) + ({rb[61], rb[62], rb[63], rb[64]} * 64'd1000);
                  pd_rec_set = (pd_rec_ps != 0);
                  if (!pd_two) begin pd_turn = corr_ps(pd_corr_r); pd_done = 1'b1; end
                end else begin
                  pd_corr_f = {rb[29], rb[30], rb[31], rb[32], rb[33], rb[34], rb[35], rb[36]};
                  pd_org_ps = ({rb[55], rb[56], rb[57], rb[58], rb[59], rb[60]} * 64'd1000000000000) + ({rb[61], rb[62], rb[63], rb[64]} * 64'd1000);
                  if (!pd_rec_set) pd_turn = corr_ps(pd_corr_r) + corr_ps(pd_corr_f);
                  else pd_turn = (pd_org_ps + corr_ps(pd_corr_f)) - (pd_rec_ps - corr_ps(pd_corr_r));
                  pd_done = 1'b1;
                end
                if (pd_done) begin
                  pd_m = (pd_t4 - pd_t1) - pd_turn;
                  mld = (fault == 8'd202) ? pd_m : pd_m / 2;
                  mld_n = mld_n + 1;
                end
              end
              if (rlt == 16'h88F7 && ((rb[21] & 8'h0F) == 8'h01 || (PDK != 0 && (rb[21] & 8'h0F) == 8'h02))) begin
                job_valid = 1'b1;
                job_seq = {rb[51], rb[52]};
                job_port = {rb[41], rb[42], rb[43], rb[44], rb[45], rb[46], rb[47], rb[48], rb[49], rb[50]};
                job_ts = rx_t0 + 8 * 800;
              end
              if (rlt == 16'h8808 && ropc == 16'h0001 && fault != 8'd15) begin
                pause_end = (({rb[7 + 16], rb[7 + 17]} == 0) ? 0 : oct + {rb[7 + 16], rb[7 + 17]} * 64);
              end
              if (rlt == 16'h8808 && ropc == 16'h0101 && fault != 8'd16) begin
                for (k = 0; k < 8; k = k + 1)
                  if (rb[7 + 17] >> k & 1)
                    pfc_end[k] = (({rb[7 + 18 + 2 * k], rb[7 + 19 + 2 * k]} == 0) ? 0 : oct + {rb[7 + 18 + 2 * k], rb[7 + 19 + 2 * k]} * 64);
              end
            end else rx_bad = rx_bad + 1;
          end else if (b != 8'hFD || rn < 7 + 64) rx_bad = rx_bad + 1;
          rin = 0;
        end else begin
          if (rn < 2176) rb[rn] = b;
          rn = rn + 1;
        end
        // ---- transmit
        if (st == 1) begin
          if (pos == 0) begin
            d[8 * l +: 8] = 8'hFB; c[l] = 1'b1;
          end else if (pos < fb_len) begin
            d[8 * l +: 8] = fb[pos]; c[l] = 1'b0;
            if (fault == 8'd22 && STA == 0 && nxt == 4 && pos == 100) begin d[8 * l +: 8] = 8'h07; c[l] = 1'b1; end
          end else begin
            d[8 * l +: 8] = 8'hFD; c[l] = 1'b1;
            if (fault == 8'd23 && STA == 0 && nxt == 3 && l < 7) begin d[8 * (l + 1) +: 8] = 8'h55; c[l + 1] = 1'b0; end
            st = 0; ifg = 1; sent = sent + 1;
          end
          pos = pos + 1;
        end else begin
          // idle octet: may a frame start here?
          if (!armed && nxt < s_n && fault == 8'd62 && STA == 0 && s_kind[nxt] == "U") nxt = nxt + 1;   // no Follow_Up after the two-step Sync
          if (!armed && nxt < s_n && s_kind[nxt] == "V" && pdm == 1) nxt = nxt + 1;                       // a one-step Pdelay_Resp has no Follow_Up
          if (!armed && nxt < s_n && cyc >= START_DELAY + (seed * 3) % 9 && ((s_kind[nxt] != "R" && s_kind[nxt] != "Y") || job_valid)) begin
            if (s_kind[nxt] == "Y") begin rj_ts = job_ts; rj_seq = job_seq; end
            build_frame(nxt);
            if (s_kind[nxt] == "R") begin rj_ts = job_ts; job_valid = 1'b0; end
            if (s_kind[nxt] == "Y") job_valid = 1'b0;
            need_gap = (s_kind[nxt] == "X" && pd_gap >= 0) ? pd_gap : s_gap[nxt];
            armed = 1;
          end
          if (armed) begin
            // minimum gap: 12 octets; with the Deficit Idle Count up to three octets less (46.3.1.4)
            min_ifg = 12 + need_gap;
            can = (l == 0) ? (ifg >= min_ifg) : ((l == 4) && (DIC != 0) && ifg >= min_ifg - ((need_gap == 0) ? (3 - dic) : 0));
            if (fault == 8'd6 && STA == 0) can = (l == 0) && (ifg >= 8);
            if (fault == 8'd20 && STA == 0 && nxt == 1) can = (l == 2) && (ifg >= 12);
            if (fault == 8'd25 && STA == 1) can = ((l == 0) || (l == 4)) && (ifg >= 4);
            // PAUSE inhibits data frames, never MAC Control frames (31B.1); a PFC pause holds the priority of the frame (31D.2)
            paused = 1'b0;
            if (!fb_ctl) begin
              if (oct < pause_end) paused = 1'b1;
              if (oct < pfc_end[fb_prio]) paused = 1'b1;
            end
            if (can && paused) held_n = held_n + 1;
            if (can && !paused) begin
              if (DIC != 0) begin
                if (ifg < 12) dic = dic + (12 - ifg);
                else if (ifg > 12) dic = (dic > ifg - 12) ? dic - (ifg - 12) : 0;
              end
              // the timestamp point of a PTP message: the octet after the SFD (octet 8), seen by the monitor one clock after it is launched
              if (fb_ptp != 8'h00) ptp_patch($time + 6400 + (l + 8) * 800);
              st = 1; pos = 0; armed = 0; nxt = nxt + 1;
              d[8 * l +: 8] = 8'hFB; c[l] = 1'b1;
              pos = 1;
            end else ifg = ifg + 1;
          end else ifg = ifg + 1;
        end
      end
      // injected defects of the character stream in an idle column (before the first frame): reserved control character, Sequence on lane 2, bad ordered set
      if (STA == 0 && cyc == 30) begin
        if (fault == 8'd19) d[31:24] = 8'h1C;
        if (fault == 8'd21) d[23:16] = 8'h9C;
        if (fault == 8'd24) begin d[7:0] = 8'h9C; d[15:8] = 8'h00; d[23:16] = 8'h00; d[31:24] = 8'h04; c[3:1] = 3'b000; end
      end
      if (fault == 8'd30 && STA == 0 && cyc == 30) tx_d <= {64{1'bx}};
      else tx_d <= d;
      tx_c <= c;
      held = held_n;
      cyc = cyc + 1;
      if (nxt >= s_n && st == 0 && !armed) done <= 1'b1;
    end
  end
endmodule
