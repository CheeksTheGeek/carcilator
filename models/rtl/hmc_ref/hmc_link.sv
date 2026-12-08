// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// HMC link layer end (link master + link slave) at FLIT granularity, written from HMC 2.1 "Link Layer", "Packet Flow Control" and "Link Retry" independently of crates/hmc
// (revision 2.1 field layout: Figures 15 .. 18). One FLIT per clock in each direction. The upper layer pushes whole packets (header FLIT first) into the transmit queue and
// receives every received FLIT with first / last marks; `ur_good` at the last FLIT says the packet is a good transaction packet (flow packets, errored packets and packets of
// an error abort are not good). Token releases go in through rel_*. State is behavioural (blocking variables in one clocked block), the ports are non-blocking.
//
//   FAULT (parameter): 1 = do not start the StartRetry stream after the first error abort (LK5)
//                      2 = do not answer the first StartRetry stream (LK8)
//                      3 = change a reserved header bit of the first retransmitted packet (LK6)
//                      4 = send IRTRY streams one packet short (LK4)
`timescale 1ps/1ps

module hmc_link #(
  parameter integer RXTOK     = 128,    // initial grant announced with TRETs
  parameter integer IRTX      = 6,      // IRTRY packets per stream
  parameter integer IRRX      = 3,      // IRTRY packets the slave counts before it acts
  parameter integer NULLHOLD  = 32,     // NULL FLITs after (re)start before the first packet
  parameter integer TIMEOUT   = 1536,   // retry timer in clocks
  parameter integer LIMIT     = 3,      // retry attempts
  parameter integer REV       = 2,      // protocol revision: 2 = HMC 2.1 field layout, 1 = revision 1.1 (openHMC layout: 8-bit retry pointers, RTC 5 bit, LNG 4 bit)
  parameter integer FAULT     = 0
) (
  input  logic         clk,
  input  logic         rst_n,
  input  logic         hold,            // the link layer is not active (training, sleep): nothing is transmitted and no transmit state advances
  input  logic         restart,         // a (re)training finished: NULLHOLD NULL FLITs follow
  input  logic [127:0] rx_d,
  input  logic         rx_v,
  output logic [127:0] tx_d,
  output logic         tx_v,
  input  logic         uq_wr,
  input  logic [127:0] uq_d,
  output logic         ur_v,
  output logic [127:0] ur_d,
  output logic         ur_first,
  output logic         ur_last,
  output logic         ur_good,
  input  logic         rel_v,
  input  logic [4:0]   rel_n,
  output logic         failed,
  output logic         err_abort,
  output logic [31:0]  n_retry
);
  localparam [31:0] POLY = 32'h741B8CD7;
  // tail layout (HMC 2.1 Figures 16 / 18; revision 1.1: RRP[7:0], FRP[15:8], SEQ[18:16], RTC[31:27] as in openHMC hmc_field_functions.h)
  localparam integer RRP_W  = (REV == 1) ? 8 : 9;
  localparam integer FRP_LO = RRP_W;
  localparam integer SEQ_LO = 2 * RRP_W;
  localparam integer RTC_LO = (REV == 1) ? 27 : 29;
  localparam integer RTC_W  = (REV == 1) ? 5 : 3;
  localparam integer FRPMOD = (REV == 1) ? 256 : 512;
  localparam integer MAXRTC = (REV == 1) ? 31 : 64;
  // HMC 2.1 Table 101 (flow commands, CMD[5:0]): NULL 000000, PRET 000001, TRET 000010, IRTRY 000011
  localparam [6:0] CMD_PRET = 7'h01, CMD_TRET = 7'h02, CMD_IRTRY = 7'h03;

  function automatic [31:0] crc_step(input [31:0] c0, input [127:0] f);
    reg [31:0] c;
    integer i;
    begin
      c = c0;
      for (i = 0; i < 128; i = i + 1) begin
        if (c[31] ^ f[i]) c = {c[30:0], 1'b0} ^ POLY; else c = {c[30:0], 1'b0};
      end
      crc_step = c;
    end
  endfunction

  function automatic integer rtc_val(input integer c);
    begin
      if (REV == 1) rtc_val = c; else
      case (c) 0: rtc_val = 0; 1: rtc_val = 1; 2: rtc_val = 2; 3: rtc_val = 4; 4: rtc_val = 8; 5: rtc_val = 16; 6: rtc_val = 32; default: rtc_val = 64; endcase
    end
  endfunction
  function automatic [4:0] lng_of(input [127:0] h);
    begin
      if (REV == 1) lng_of = {1'b0, h[10:7]}; else lng_of = h[11:7];
    end
  endfunction
  function automatic integer rtc_code(input integer n);
    begin
      if (REV == 1) rtc_code = (n > 31) ? 31 : n; else
      if (n >= 64) rtc_code = 7; else if (n >= 32) rtc_code = 6; else if (n >= 16) rtc_code = 5; else if (n >= 8) rtc_code = 4;
      else if (n >= 4) rtc_code = 3; else if (n >= 2) rtc_code = 2; else if (n >= 1) rtc_code = 1; else rtc_code = 0;
    end
  endfunction

  // ---- declarations (before any use)
  reg [127:0] pk [0:16];                // packet under construction
  reg [127:0] cur [0:16];               // packet being sent
  reg [127:0] ra [0:16];                // packet being received
  reg [127:0] uq [0:255];               // transmit queue
  reg [127:0] rbuf [0:511];             // retry buffer
  integer sp_pos [0:255];
  integer sp_frp [0:255];
  integer sp_len [0:255];
  integer sp_h, sp_t, sp_n;
  integer uq_w, uq_r, uq_pk, uq_cnt_in, uq_lng;
  integer wpos, seq, tokens, ret_tok, rrp_val;
  reg     rrp_pend;
  integer null_left;
  integer mode, mode_n, rep_i;
  reg     pend_start, pend_link, q_nostart, q_noclear, q_alter;
  integer cur_n, cur_i;
  integer ra_n, ra_len, rx_seq;
  reg     eabort, fail;
  integer cnt_start, cnt_clear, timer, attempts, nret;
  integer i, k, np, tk, ri, lng;
  reg [31:0] crc_calc;
  reg [127:0] f, txf;
  reg [6:0]  cmd;
  reg        got_pkt, deliver;
  reg        o_v, o_rv, o_rf, o_rl, o_rg;
  reg [127:0] o_d, o_rd;

  // CRC of pk[0..n-1]; the CRC field (bits 127:96 of the last FLIT) counts as zero
  function automatic [31:0] pk_crc(input integer n);
    reg [31:0] c;
    integer j;
    reg [127:0] ff;
    begin
      c = 32'd0;
      for (j = 0; j < n; j = j + 1) begin
        ff = pk[j];
        if (j == n - 1) ff[127:96] = 32'd0;
        c = crc_step(c, ff);
      end
      pk_crc = c;
    end
  endfunction

  function automatic [31:0] ra_crc(input integer n);
    reg [31:0] c;
    integer j;
    reg [127:0] ff;
    begin
      c = 32'd0;
      for (j = 0; j < n; j = j + 1) begin
        ff = ra[j];
        if (j == n - 1) ff[127:96] = 32'd0;
        c = crc_step(c, ff);
      end
      ra_crc = c;
    end
  endfunction

  // tail fields of pk[n-1]: RTC [31:29], SEQ [20:18], FRP [17:9], RRP [8:0] of the upper 64 bits; then the CRC
  task automatic build_tail(input integer n, input integer s, input integer frp, input integer rrp, input integer rtc);
    reg [63:0] t;
    begin
      t = pk[n-1][127:64];
      t[RTC_LO +: RTC_W] = rtc[RTC_W-1:0];
      t[SEQ_LO +: 3] = s[2:0];
      t[FRP_LO +: RRP_W] = frp[RRP_W-1:0];
      t[0 +: RRP_W] = rrp[RRP_W-1:0];
      t[63:32] = 32'd0;
      pk[n-1][127:64] = t;
      pk[n-1][127:96] = pk_crc(n);
    end
  endtask

  task automatic flow_pkt(input [6:0] code, input integer s, input integer frp, input integer rrp, input integer rtc);
    begin
      pk[0] = 128'd0;
      pk[0][6:0] = code;
      if (REV == 1) begin pk[0][10:7] = 4'd1; pk[0][14:11] = 4'd1; end else pk[0][11:7] = 5'd1;
      build_tail(1, s, frp, rrp, rtc);
    end
  endtask

  task automatic save_and_send(input integer n);
    integer j;
    begin
      sp_pos[sp_t] = wpos; sp_frp[sp_t] = (wpos + n) % FRPMOD; sp_len[sp_t] = n;
      for (j = 0; j < n; j = j + 1) rbuf[(wpos + j) % FRPMOD] = pk[j];
      wpos = (wpos + n) % FRPMOD;
      sp_t = (sp_t + 1) % 256; sp_n = sp_n + 1;
      for (j = 0; j < n; j = j + 1) cur[j] = pk[j];
      cur_n = n; cur_i = 1;
    end
  endtask

  task automatic retire(input integer r);
    integer j, idx;
    reg found;
    begin
      found = 1'b0;
      for (j = 0; j < sp_n; j = j + 1) begin
        idx = (sp_h + j) % 256;
        if (!found && sp_frp[idx] == r) begin
          found = 1'b1;
          sp_h = (sp_h + j + 1) % 256;
          sp_n = sp_n - (j + 1);
          if (mode == 3) begin rep_i = rep_i - (j + 1); if (rep_i < 0) rep_i = 0; if (rep_i >= sp_n) mode = 0; end
        end
      end
    end
  endtask

  task automatic abort_err;
    begin
      if (!eabort) begin
        eabort = 1'b1; timer = 0; attempts = 0; cnt_start = 0; cnt_clear = 0; nret = nret + 1;
        if (FAULT == 1 && !q_nostart) q_nostart = 1'b1; else pend_start = 1'b1;
      end
    end
  endtask

  always @(posedge clk) begin
    if (!rst_n) begin
      uq_w = 0; uq_r = 0; uq_pk = 0; uq_cnt_in = 0; uq_lng = 0; sp_h = 0; sp_t = 0; sp_n = 0; wpos = 0; seq = 1; tokens = 0; ret_tok = RXTOK; rrp_val = 0; rrp_pend = 1'b0;
      null_left = NULLHOLD; mode = 0; mode_n = 0; rep_i = 0; pend_start = 1'b0; pend_link = 1'b0; q_nostart = 1'b0; q_noclear = 1'b0; q_alter = 1'b0;
      cur_n = 0; cur_i = 0; ra_n = 0; ra_len = 0; rx_seq = 0; eabort = 1'b0; cnt_start = 0; cnt_clear = 0; timer = 0; attempts = 0; fail = 1'b0; nret = 0;
      o_d = 128'd0; o_v = 1'b0; o_rv = 1'b0; o_rf = 1'b0; o_rl = 1'b0; o_rg = 1'b0; o_rd = 128'd0;
    end else begin
      o_rv = 1'b0; o_rf = 1'b0; o_rl = 1'b0; o_rg = 1'b0;
      if (restart) begin null_left = NULLHOLD; ra_n = 0; cur_n = 0; cur_i = 0; end
      if (rel_v) ret_tok = ret_tok + rel_n;
      // ---------------------------------------------------------- the upper layer pushes a FLIT
      if (uq_wr) begin
        uq[uq_w] = uq_d; uq_w = (uq_w + 1) % 256;
        if (uq_cnt_in == 0) begin uq_lng = lng_of(uq_d); uq_cnt_in = 1; end else uq_cnt_in = uq_cnt_in + 1;
        if (uq_cnt_in == uq_lng) begin uq_cnt_in = 0; uq_pk = uq_pk + 1; end
      end
      // ---------------------------------------------------------- receive
      deliver = 1'b0;
      if (rx_v) begin
        if (ra_n == 0) begin
          if (rx_d == 128'd0) begin cnt_start = 0; cnt_clear = 0; end
          else begin
            ra_len = lng_of(rx_d);
            if (ra_len == 0 || ra_len > 17) begin abort_err(); cnt_start = 0; cnt_clear = 0; end
            else begin ra[0] = rx_d; ra_n = 1; o_rv = 1'b1; o_rd = rx_d; o_rf = 1'b1; end
          end
        end else begin
          ra[ra_n] = rx_d; ra_n = ra_n + 1; o_rv = 1'b1; o_rd = rx_d;
        end
        if (ra_n != 0 && ra_n == ra_len) begin
          o_rl = 1'b1;
          crc_calc = ra_crc(ra_len);
          f = ra[ra_len-1];
          cmd = ra[0][6:0];
          if (f[127:96] != crc_calc && f[127:96] != ~crc_calc) begin
            abort_err(); cnt_start = 0; cnt_clear = 0;
          end else if (cmd == CMD_IRTRY) begin
            if (f[64+FRP_LO] && !f[64+FRP_LO+1]) begin
              cnt_clear = 0; cnt_start = cnt_start + 1;
              if (cnt_start == IRRX) begin
                retire(f[64 +: RRP_W]);
                if (FAULT == 2 && !q_noclear) q_noclear = 1'b1; else pend_link = 1'b1;
              end else if (!eabort) retire(f[64 +: RRP_W]);
            end else if (f[64+FRP_LO+1] && !f[64+FRP_LO]) begin
              cnt_start = 0; cnt_clear = cnt_clear + 1;
              if (cnt_clear == IRRX && eabort) begin eabort = 1'b0; timer = 0; attempts = 0; retire(f[64 +: RRP_W]); end
              else if (!eabort) retire(f[64 +: RRP_W]);
            end else if (!eabort) retire(f[64 +: RRP_W]);
          end else begin
            cnt_start = 0; cnt_clear = 0;
            if (!eabort) begin
              if (cmd == CMD_PRET) begin
                retire(f[64 +: RRP_W]);
              end else if (f[64+SEQ_LO +: 3] != ((rx_seq + 1) & 7)) begin
                abort_err();
              end else begin
                rx_seq = f[64+SEQ_LO +: 3];
                retire(f[64 +: RRP_W]);
                rrp_val = f[64+FRP_LO +: RRP_W]; rrp_pend = 1'b1;
                tokens = tokens + rtc_val(f[64+RTC_LO +: RTC_W]);
                if (cmd != CMD_TRET && f[127:96] == crc_calc) deliver = 1'b1;
              end
            end
          end
          o_rg = deliver;
          ra_n = 0;
        end
      end
      // ---------------------------------------------------------- retry timer
      if (eabort && !fail) begin
        timer = timer + 1;
        if (timer >= TIMEOUT) begin
          timer = 0;
          if (attempts < LIMIT) begin attempts = attempts + 1; pend_start = 1'b1; end else fail = 1'b1;
        end
      end
      // ---------------------------------------------------------- transmit
      txf = 128'd0;
      if (hold) begin
        txf = 128'd0;
      end else if (cur_i < cur_n) begin
        txf = cur[cur_i]; cur_i = cur_i + 1;
      end else if (null_left > 0) begin
        null_left = null_left - 1;
      end else begin
        if (mode == 0) begin
          if (pend_start) begin pend_start = 1'b0; mode = 1; mode_n = (FAULT == 4) ? IRTX - 1 : IRTX; end
          else if (pend_link) begin pend_link = 1'b0; mode = 2; mode_n = (FAULT == 4) ? IRTX - 1 : IRTX; end
        end
        if (mode == 1) begin
          flow_pkt(CMD_IRTRY, 0, 1, rrp_val, 0);
          rrp_pend = 1'b0;
          txf = pk[0]; mode_n = mode_n - 1;
          if (mode_n <= 0) begin if (pend_link) begin pend_link = 1'b0; mode = 2; mode_n = IRTX; end else mode = 0; end
        end else if (mode == 2) begin
          flow_pkt(CMD_IRTRY, 0, 2, rrp_val, 0);
          rrp_pend = 1'b0;
          txf = pk[0]; mode_n = mode_n - 1;
          if (mode_n <= 0) begin if (sp_n == 0) mode = 0; else begin mode = 3; rep_i = 0; end end
        end else if (mode == 3) begin
          ri = (sp_h + rep_i) % 256;
          np = sp_len[ri];
          for (k = 0; k < np; k = k + 1) pk[k] = rbuf[(sp_pos[ri] + k) % FRPMOD];
          pk[np-1][64 +: RRP_W] = rrp_val[RRP_W-1:0];
          if (FAULT == 3 && !q_alter) begin q_alter = 1'b1; pk[0][23] = ~pk[0][23]; end
          pk[np-1][127:96] = 32'd0; pk[np-1][127:96] = pk_crc(np);
          rrp_pend = 1'b0;
          for (k = 0; k < np; k = k + 1) cur[k] = pk[k];
          cur_n = np; cur_i = 1; txf = cur[0];
          rep_i = rep_i + 1;
          if (rep_i >= sp_n) mode = 0;
        end else begin
          got_pkt = 1'b0;
          if (uq_pk > 0) begin
            lng = lng_of(uq[uq_r]);
            if (tokens >= lng && sp_n < 400) begin
              for (k = 0; k < lng; k = k + 1) pk[k] = uq[(uq_r + k) % 256];
              tk = rtc_code(ret_tok > MAXRTC ? MAXRTC : ret_tok);
              ret_tok = ret_tok - rtc_val(tk);
              build_tail(lng, seq, (wpos + lng) % FRPMOD, rrp_val, tk);
              seq = (seq + 1) & 7; tokens = tokens - lng;
              uq_r = (uq_r + lng) % 256; uq_pk = uq_pk - 1;
              save_and_send(lng); txf = cur[0]; rrp_pend = 1'b0; got_pkt = 1'b1;
            end
          end
          if (!got_pkt && ret_tok > 0 && sp_n < 400) begin
            tk = rtc_code(ret_tok > MAXRTC ? MAXRTC : ret_tok);
            ret_tok = ret_tok - rtc_val(tk);
            flow_pkt(CMD_TRET, seq, (wpos + 1) % FRPMOD, rrp_val, tk);
            seq = (seq + 1) & 7;
            save_and_send(1); txf = cur[0]; rrp_pend = 1'b0; got_pkt = 1'b1;
          end
          if (!got_pkt && rrp_pend) begin
            flow_pkt(CMD_PRET, 0, 0, rrp_val, 0);
            txf = pk[0]; rrp_pend = 1'b0;
          end
        end
      end
      o_d = txf; o_v = 1'b1;
    end
  end

  always @(posedge clk) begin
    tx_d <= o_d; tx_v <= o_v;
    ur_v <= o_rv; ur_d <= o_rd; ur_first <= o_rf; ur_last <= o_rl; ur_good <= o_rg;
    failed <= fail; err_abort <= eabort; n_retry <= nret;
  end
endmodule
