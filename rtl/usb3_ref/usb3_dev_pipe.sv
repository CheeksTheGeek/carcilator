// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A small USB 3.x (Gen 1x1, SuperSpeed) device controller behind a PIPE 7.1 interface (USB mode, 5 GT/s, 8-bit, one symbol per PCLK): the upstream port's MAC
// (receiver detect, LTSSM: Rx.Detect, Polling.LFPS / RxEQ / Active / Configuration / Idle, U0, U1, U2, U3, Recovery; scrambler, framing, CRC-16 / -5 / -32, link
// layer: header sequence numbers, LGOOD / LCRD / LBAD / LRTY, LUP, LGO_Ux handshake, LFPS exit) and a function: the default control pipe (GET_DESCRIPTOR device /
// configuration, SET_ADDRESS, SET_CONFIGURATION, SET_SEL / SET_ISOCH_DELAY accepted, STALL for the rest) and a bulk loopback (endpoint 1 OUT -> 4 KiB, 4 packets ->
// endpoint 1 IN, bMaxBurst 0). Sources: USB 3.2 R1.1 ch. 6.4, 6.9, 7.2, 7.5, 8 and PIPE 7.1 (docs/ref/usb3/README.md). Choices the specifications leave open
// ("defined here"): one header packet outstanding at a time, an Rx queue of four header packets (four credits), one data payload buffer on the OUT side, a response is
// queued the cycle after the request is processed, loopback depth, descriptor contents, LFPS burst lengths (Polling 1 us / 10 us; exit answer 1.2 us from U1, 81 us from
// U2 / U3), PHY sequencing (P0 for every LFPS and for training; U1 = P1, U2 = P2, U3 = P3; the host always initiates low power entry and exit).
// Device-initiated power management (build-time parameters, all off by default): DEV_PM_IDLE (one LGO_U1 / LGO_U2 request after this many idle cycles once the host
// set U1_ENABLE / U2_ENABLE), ECHO_DELAY (loopback echo available this many cycles after its OUT packet), DEV_WAKE (leave U1 / U2 by LFPS when the echo is ready, the
// ERDY then follows in U0), U3_WAKE (remote wakeup from U3 after this many cycles: LFPS wakeup, then a FUNCTION_WAKE device notification).
// Inband reset: a TS2 with the Reset bit in Polling / Recovery.Configuration makes the upstream port go through Hot Reset.Active (TS2 with Reset, at least 16, then de-asserted) and
// Hot Reset.Exit (idle symbols) to U0 with the function reset (address 0, unconfigured, endpoint state cleared); WARM_DET (cycles, 0 = off) detects a Warm Reset (LFPS this long),
// answers it with LFPS until the downstream LFPS ends, resets the port configuration and starts again at Rx.Detect.
// Endpoint 2 IN (bulk with streams, active streams named by vendor request 51h, device IN Stream Protocol State Machine of 8.12.1.4.2) and endpoint 3 IN
// (isochronous, 64 byte packets, PING / PING_RESPONSE, one or two data packets per service interval) are implemented; the Rust host drives them.
// Not implemented: Loopback, Compliance, isochronous OUT, stream OUT, DPP abort.
//
// fault[3:0] (each is caught by one rule of the host-side checkers, tools/usb3/run_all.sh):
//   1 the first bulk IN data packet header carries a wrong CRC-16        U3-K1
//   2 one LCRD is sent twice (one credit more than there are buffers)     U3-L5
//   3 a data packet header is sent with a skipped sequence number         U3-L1
//   4 the LFPS answer to a U1 exit lasts 400 ns instead of 1.2 us         U3-P4
//   5 the second TS2 of Polling.Configuration has TS1 identifier symbols   U3-T1
//   6 the device-initiated entry is LGO_U3 (an upstream port never requests U3)       U3-P8   (needs DEV_PM_IDLE)
//   7 the device leaves U1 at once, without the U1 minimum residency time            U3-P9   (needs DEV_PM_IDLE and DEV_WAKE)
//   8 the U3 wakeup LFPS lasts 40 us instead of 81 us                                  U3-P4   (needs U3_WAKE)
//   9 a FUNCTION_WAKE notification although function remote wake is not enabled        U3-X8   (needs U3_WAKE)
//  10 LGO_U1 requested while a header packet is not yet acknowledged                   U3-P2   (needs DEV_PM_IDLE)
//  11 a Hot Reset leaves the device address and a pending ERDY untouched               U3-X9
//  12 the Hot Reset TS2 ordered sets carry the Reset bit only four times               U3-T4
//  13 a Warm Reset is detected 8 times too late (never within the reset)               U3-P11  (needs WARM_DET)
//  14 LGO_U2 requested although only U1_ENABLE was set                                  U3-P12  (needs DEV_PM_IDLE, DEV_PM_UX=1)
//  15 the PING_RESPONSE names endpoint 2 although the PING was for another endpoint     U3-I1   (isochronous program)
//  16 the second isochronous data packet has sequence number 2                         U3-I3
//  17 the last isochronous data packet of a service interval has LPF 0                  U3-I4
//  18 a stream data packet carries Stream ID 0                                          U3-S1   (stream program)
//  19 a stream data packet is sent in Idle instead of the ERDY proposing a stream        U3-S2   (stream program)
`timescale 1ps/1ps

module usb3_dev_pipe #(
  parameter integer TSEQ_SETS = 65536,
  parameter integer QUIET     = 6000000,   // Rx.Detect.Quiet in PCLK cycles (12 ms)
  parameter integer U2_TIMEOUT = 0,        // U1 -> U2 inactivity timer in cycles (0 = off)
  parameter integer DEV_PM_IDLE = 0,       // device-initiated U1 / U2 entry after this many idle cycles (0 = off)
  parameter integer DEV_PM_UX = 1,         // 1: LGO_U1, 2: LGO_U2
  parameter integer ECHO_DELAY = 0,        // cycles from a stored OUT packet to its echo being available on IN
  parameter integer DEV_WAKE = 0,          // leave U1 / U2 by LFPS when the echo is ready
  parameter integer U3_WAKE = 0,           // remote wakeup from U3 after this many cycles (0 = off)
  parameter integer WARM_DET = 0           // Warm Reset detection time in cycles (0 = no detection)
) (
  input  logic        pclk,
  // PIPE: MAC to PHY
  output logic        reset_n,
  output logic [3:0]  power_down,
  output logic [7:0]  tx_data,
  output logic        tx_data_k,
  output logic        tx_elec_idle,
  output logic        tx_detect_rx,
  output logic        rx_termination,
  output logic        rx_polarity,
  // PIPE: PHY to MAC
  input  logic        phy_status,
  input  logic        rx_valid,
  input  logic [7:0]  rx_data,
  input  logic        rx_data_k,
  input  logic        rx_elec_idle,
  input  logic [2:0]  rx_status,
  input  logic [5:0]  fault
);
  // ---- constants ----
  localparam [7:0] K_COM = 8'hBC, K_SKP = 8'h3C, K_SDP = 8'h5C, K_EDB = 8'h7C, K_SHP = 8'hFB, K_END = 8'hFD, K_SLC = 8'hFE, K_EPF = 8'hF7;
  localparam integer S_RST = 0, S_RXD_Q = 1, S_RXD_A = 2, S_POLL_LFPS = 4, S_POLL_EQ = 5, S_POLL_ACT = 6, S_POLL_CFG = 7, S_POLL_IDLE = 8, S_U0 = 9,
                     S_UX = 10, S_REC_ACT = 11, S_REC_CFG = 12, S_REC_IDLE = 13, S_INACT = 14, S_UX_ENTER = 15, S_UX_EXIT = 17,
                     S_HOT_ACT = 18, S_HOT_EXIT = 19, S_WARM = 20;
  localparam integer U_NONE = 0, U_IDLE = 1, U_TS1 = 2, U_TS2 = 3, U_TSEQ = 4, U_SKP = 5, U_LC = 6, U_HP = 7, U_DPP = 8;
  localparam [10:0] LC_GO1 = 11'h201, LC_LPMA = 11'h380;
  localparam [10:0] LC_GOOD0 = 11'h000, LC_LCRD0 = 11'h080, LC_LRTY = 11'h100, LC_LBAD = 11'h180, LC_LAU = 11'h280, LC_LXU = 11'h300, LC_LUP = 11'h400;

  // ---- state (all declared before use) ----
  integer st, cyc, t_st;
  logic   pd_wait;
  integer det_state;
  integer lf_ph, lf_tx_n, lf_rx_n, lf_rx_len, lf_sent_at_first;
  logic   lf_rx_prev, lfps_now;
  integer ux_kind, ux_exit_len, ux_t;
  integer tseq_n;
  integer u_type, u_idx, u_len;
  logic [15:0] t_lfsr;
  integer skp_y;
  logic [7:0] hp_b [0:15];
  logic [7:0] tx_dpp [0:1023];
  integer     tx_dpp_len;
  logic [31:0] tx_dpp_crc;
  logic [7:0] lc_lo, lc_hi;
  logic [7:0] tx_linkfn;
  logic       tx_ts_bad;
  integer     n_ts2;
  logic [8:0] tsr [0:15];
  integer ts_consec, after_first, idle_consec;
  logic [7:0] ts_last_lf;
  logic       ts_last_two, ts_seen_any, first_seen;
  logic [15:0] r_lfsr;
  integer rp_st, rp_cnt;
  logic [7:0] rp_kind;
  logic [7:0] rxh [0:15];
  logic [7:0] rxl [0:3];
  logic [7:0] rx_dpp [0:1027];
  integer rx_dpp_n;
  logic   ev_hp, ev_lc, ev_dpp, rx_dpp_end_ok;
  // link layer
  logic [2:0] tx_seq, rx_seq, out_seq;
  logic   out_valid, out_has_dpp, out_resent, out_taken, need_tx, dpp_follow, tx_pend;
  logic [31:0] out_dw0, out_dw1, out_dw2;
  integer remote_credit, local_free, hp_fail;
  logic [1:0] tx_cred_idx, rx_cred_idx;
  logic   got_adv, got_cred, rx_bad, want_rec, ever_u0;
  integer lcq_n;
  logic [10:0] lcq [0:7];
  integer rx_act_t, last_tx_t, pend_t;
  integer pm_state, pm_ux, pm_t;
  integer traffic_t, lb_ready_t, pend_go_ux;
  logic   pend_go, func_wake_en, wake_init, exit_peer_seen, wake_notif_pend, dev_pm_done, u1_en, u2_en;
  logic   fault6_done, fault7_done, fault8_done, fault9_done, fault10_done;
  integer hot_sent, hot_clean_seen, hot_clean_sent;
  logic   warm_armed;
  logic [10:0] lc_info;
  logic [15:0] lcw_w;
  // rx header queue
  logic [31:0] q0 [0:3];
  logic [31:0] q1 [0:3];
  logic [31:0] q2 [0:3];
  logic        q_dp [0:3];
  logic        q_ready [0:3];
  logic        q_bad [0:3];
  integer q_rd, q_wr, q_n, p_i;
  // function state
  logic [6:0] dev_addr, new_addr;
  logic       addr_pending, configured;
  integer     ctl_stage, ctl_which, ctl_len;
  logic [4:0] out_expect, in_next, in_inflight_seq;
  logic [7:0] lb [0:4095];
  integer     lb_len [0:3];
  integer     lb_rd, lb_wr, lb_cnt, lb_wptr, lb_rptr;
  logic       in_inflight, out_nrdy, in_nrdy;
  // stream endpoint 2 (device IN Stream Protocol State Machine: 0 Disabled, 1 Idle, 2 Start Stream, 3 Move Data) and isochronous endpoint 3
  integer     sp_state, sp_cs, sp_n, iso_n, iso_cur;
  logic [2:0] sp_ready;
  logic [4:0] sp_seq;
  logic       sp_erdy_due, iso_more, iso_two;
  integer     in_inflight_len, in_inflight_off;
  logic       fault1_done, fault2_done, fault3_done, fault4_done, fault5_done;
  logic [3:0] o_pd;
  logic       o_txei, o_txdet, o_term, o_rst;

  // ---- helper functions ----
  function automatic [15:0] lfsr_adv(input [15:0] l);
    logic [15:0] o;
    begin
      o[0] = l[8];  o[1] = l[9];  o[2] = l[10]; o[3] = l[11] ^ l[8]; o[4] = l[12] ^ l[9] ^ l[8]; o[5] = l[13] ^ l[10] ^ l[9] ^ l[8];
      o[6] = l[14] ^ l[11] ^ l[10] ^ l[9]; o[7] = l[15] ^ l[12] ^ l[11] ^ l[10]; o[8] = l[0] ^ l[13] ^ l[12] ^ l[11];
      o[9] = l[1] ^ l[14] ^ l[13] ^ l[12]; o[10] = l[2] ^ l[15] ^ l[14] ^ l[13]; o[11] = l[3] ^ l[15] ^ l[14]; o[12] = l[4] ^ l[15];
      o[13] = l[5]; o[14] = l[6]; o[15] = l[7];
      lfsr_adv = o;
    end
  endfunction
  function automatic [7:0] lfsr_mask(input [15:0] l);
    integer i;
    logic [7:0] m;
    begin
      for (i = 0; i < 8; i = i + 1) m[i] = l[15 - i];
      lfsr_mask = m;
    end
  endfunction
  function automatic [15:0] crc16_byte(input [15:0] c, input [7:0] d);
    integer i;
    logic fb;
    logic [15:0] r;
    begin
      r = c;
      for (i = 0; i < 8; i = i + 1) begin
        fb = r[15] ^ d[i];
        r = {r[14:0], 1'b0};
        if (fb) r = r ^ 16'h100b;
      end
      crc16_byte = r;
    end
  endfunction
  function automatic [31:0] crc32_byte(input [31:0] c, input [7:0] d);
    integer i;
    logic fb;
    logic [31:0] r;
    begin
      r = c;
      for (i = 0; i < 8; i = i + 1) begin
        fb = r[31] ^ d[i];
        r = {r[30:0], 1'b0};
        if (fb) r = r ^ 32'h04c11db7;
      end
      crc32_byte = r;
    end
  endfunction
  function automatic [15:0] rev16(input [15:0] v);
    integer i;
    logic [15:0] r;
    begin
      for (i = 0; i < 16; i = i + 1) r[i] = v[15 - i];
      rev16 = r;
    end
  endfunction
  function automatic [31:0] rev32(input [31:0] v);
    integer i;
    logic [31:0] r;
    begin
      for (i = 0; i < 32; i = i + 1) r[i] = v[31 - i];
      rev32 = r;
    end
  endfunction
  function automatic [4:0] crc5_field(input [10:0] info);
    integer i;
    logic fb;
    logic [4:0] c, r, f;
    begin
      c = 5'h1f;
      for (i = 0; i < 11; i = i + 1) begin
        fb = c[4] ^ info[i];
        c = {c[3:0], 1'b0};
        if (fb) c = c ^ 5'h05;
      end
      r = ~c;
      for (i = 0; i < 5; i = i + 1) f[i] = r[4 - i];
      crc5_field = f;
    end
  endfunction
  function automatic [7:0] desc_byte(input integer which, input integer i);
    begin
      desc_byte = 8'h00;
      if (which == 1) begin
        case (i)
          0: desc_byte = 18;  1: desc_byte = 1;  2: desc_byte = 8'h00; 3: desc_byte = 8'h03; 4: desc_byte = 8'hff; 5: desc_byte = 8'hff; 6: desc_byte = 8'hff;
          7: desc_byte = 9;   8: desc_byte = 8'h34; 9: desc_byte = 8'h12; 10: desc_byte = 8'h78; 11: desc_byte = 8'h56; 12: desc_byte = 8'h00; 13: desc_byte = 8'h01;
          17: desc_byte = 1;
          default: desc_byte = 0;
        endcase
      end else begin
        case (i)
          0: desc_byte = 9; 1: desc_byte = 2; 2: desc_byte = 70; 4: desc_byte = 1; 5: desc_byte = 1; 7: desc_byte = 8'hc0; 8: desc_byte = 8'h32;
          9: desc_byte = 9; 10: desc_byte = 4; 13: desc_byte = 2; 14: desc_byte = 8'hff;
          18: desc_byte = 7; 19: desc_byte = 5; 20: desc_byte = 8'h01; 21: desc_byte = 2; 23: desc_byte = 8'h04;
          25: desc_byte = 6; 26: desc_byte = 8'h30;
          31: desc_byte = 7; 32: desc_byte = 5; 33: desc_byte = 8'h81; 34: desc_byte = 2; 36: desc_byte = 8'h04;
          38: desc_byte = 6; 39: desc_byte = 8'h30;
          // endpoint 2 IN: bulk with streams (companion bmAttributes MaxStreams = 2); endpoint 3 IN: isochronous, 64 bytes, bMaxBurst 1, 104 bytes per interval
          44: desc_byte = 7; 45: desc_byte = 5; 46: desc_byte = 8'h82; 47: desc_byte = 2; 49: desc_byte = 8'h04;
          51: desc_byte = 6; 52: desc_byte = 8'h30; 54: desc_byte = 2;
          57: desc_byte = 7; 58: desc_byte = 5; 59: desc_byte = 8'h83; 60: desc_byte = 1; 61: desc_byte = 64; 63: desc_byte = 1;
          64: desc_byte = 6; 65: desc_byte = 8'h30; 66: desc_byte = 1; 68: desc_byte = 104;
          default: desc_byte = 0;
        endcase
      end
    end
  endfunction

  // the symbol {k, scramble, d} of unit `ut` at index `idx`
  function automatic [9:0] unit_sym(input integer ut, input integer idx);
    logic [7:0] d;
    logic k, sc;
    integer j;
    begin
      d = 8'h00; k = 1'b0; sc = 1'b0;
      case (ut)
        U_IDLE: sc = 1'b1;
        U_SKP:  begin d = K_SKP; k = 1'b1; end
        U_TS1, U_TS2: begin
          if (idx < 4) begin d = K_COM; k = 1'b1; end
          else if (idx == 4) d = 8'h00;
          else if (idx == 5) d = tx_linkfn;
          else d = (ut == U_TS1) ? 8'h4a : 8'h45;
          if (ut == U_TS2 && tx_ts_bad && idx == 8) d = 8'h4a;
        end
        U_TSEQ: begin
          if (idx == 0) begin d = K_COM; k = 1'b1; end
          else if (idx < 16) begin
            case (idx)
              1: d = 8'hff; 2: d = 8'h17; 3: d = 8'hc0; 4: d = 8'h14; 5: d = 8'hb2; 6: d = 8'he7; 7: d = 8'h02; 8: d = 8'h82; 9: d = 8'h72;
              10: d = 8'h6e; 11: d = 8'h28; 12: d = 8'ha6; 13: d = 8'hbe; 14: d = 8'h6d; default: d = 8'hbf;
            endcase
          end else d = 8'h4a;
        end
        U_LC: begin
          if (idx < 3) begin d = K_SLC; k = 1'b1; end
          else if (idx == 3) begin d = K_EPF; k = 1'b1; end
          else begin sc = 1'b1; d = (idx == 4 || idx == 6) ? lc_lo : lc_hi; end
        end
        U_HP: begin
          if (idx < 3) begin d = K_SHP; k = 1'b1; end
          else if (idx == 3) begin d = K_EPF; k = 1'b1; end
          else begin sc = 1'b1; d = hp_b[idx - 4]; end
        end
        U_DPP: begin
          if (idx < 3) begin d = K_SDP; k = 1'b1; end
          else if (idx == 3) begin d = K_EPF; k = 1'b1; end
          else if (idx < 4 + tx_dpp_len) begin sc = 1'b1; d = tx_dpp[idx - 4]; end
          else if (idx < 8 + tx_dpp_len) begin sc = 1'b1; j = idx - 4 - tx_dpp_len; d = tx_dpp_crc >> (8 * j); end
          else if (idx < 11 + tx_dpp_len) begin d = K_END; k = 1'b1; end
          else begin d = K_EPF; k = 1'b1; end
        end
        default: ;
      endcase
      unit_sym = {k, sc, d};
    end
  endfunction

  function automatic integer unit_len(input integer ut);
    begin
      case (ut)
        U_SKP: unit_len = 2;
        U_TS1, U_TS2: unit_len = 16;
        U_TSEQ: unit_len = 32;
        U_LC: unit_len = 8;
        U_HP: unit_len = 20;
        U_DPP: unit_len = 12 + tx_dpp_len;
        default: unit_len = 1;
      endcase
    end
  endfunction

  // ---- tasks ----
  task automatic push_lc(input [10:0] info);
    begin
      if (lcq_n < 8) begin
        lcq[lcq_n] = info;
        lcq_n = lcq_n + 1;
      end
    end
  endtask
  task automatic push_lc_front(input [10:0] info);
    integer k;
    begin
      for (k = 7; k > 0; k = k - 1) lcq[k] = lcq[k - 1];
      lcq[0] = info;
      if (lcq_n < 8) lcq_n = lcq_n + 1;
    end
  endtask
  task automatic pop_lc();
    integer k;
    begin
      lc_info = lcq[0];
      for (k = 0; k < 7; k = k + 1) lcq[k] = lcq[k + 1];
      lcq_n = lcq_n - 1;
    end
  endtask

  task automatic build_hp(input [31:0] d0, input [31:0] d1, input [31:0] d2, input [2:0] seq, input dl, input badcrc);
    integer k;
    logic [15:0] c, f, w;
    logic [10:0] info;
    begin
      for (k = 0; k < 4; k = k + 1) begin
        hp_b[k] = d0 >> (8 * k);
        hp_b[4 + k] = d1 >> (8 * k);
        hp_b[8 + k] = d2 >> (8 * k);
      end
      c = 16'hffff;
      for (k = 0; k < 12; k = k + 1) c = crc16_byte(c, hp_b[k]);
      f = rev16(~c);
      if (badcrc) f = f ^ 16'h00ff;
      hp_b[12] = f[7:0];
      hp_b[13] = f[15:8];
      info = {1'b0, dl, 3'b000, 3'b000, seq};
      w = {crc5_field(info), info};
      hp_b[14] = w[7:0];
      hp_b[15] = w[15:8];
    end
  endtask

  // emit one symbol of the current unit (starting `next` when the current one is finished); scrambles it
  task automatic emit(input integer next);
    logic [9:0] s;
    logic [7:0] o;
    begin
      if (u_idx >= u_len) begin
        u_type = next;
        u_idx = 0;
        u_len = unit_len(next);
      end
      s = unit_sym(u_type, u_idx);
      u_idx = u_idx + 1;
      o = s[7:0];
      if (s[9] && s[7:0] == K_COM) t_lfsr = 16'hffff;
      else if (s[9] && s[7:0] == K_SKP) begin end
      else begin
        if (!s[9] && s[8]) o = s[7:0] ^ lfsr_mask(t_lfsr);
        t_lfsr = lfsr_adv(t_lfsr);
      end
      tx_data <= o;
      tx_data_k <= s[9];
      if (!(s[9] && s[7:0] == K_SKP)) skp_y = skp_y + 1;
    end
  endtask

  task automatic go_state(input integer s);
    begin
      st = s;
      t_st = cyc;
      u_len = 0; u_idx = 0;
      ts_consec = 0; first_seen = 0; after_first = 0; idle_consec = 0; ts_seen_any = 0;
    end
  endtask

  task automatic queue_tp(input [3:0] sub, input [3:0] ep, input dir_in, input [4:0] nump, input [4:0] seq, input rty);
    logic [31:0] d1;
    begin
      d1 = 32'h0;
      d1[3:0] = sub;
      if (sub == 4'd1) begin
        d1[6] = rty; d1[7] = dir_in; d1[11:8] = ep; d1[20:16] = nump; d1[25:21] = seq;
      end else begin
        d1[7] = dir_in; d1[11:8] = ep;
        if (sub == 4'd3) d1[20:16] = nump;
      end
      out_dw0 = {dev_addr, 20'h0, 5'b00100};
      out_dw1 = d1; out_dw2 = 32'h0;
      out_has_dpp = 0;
      tx_pend = 1;
    end
  endtask

  task automatic queue_lmp(input [3:0] sub, input [22:0] w0, input [31:0] dw1);
    begin
      out_dw0 = {w0, sub, 5'b00000};
      out_dw1 = dw1; out_dw2 = 32'h0;
      out_has_dpp = 0;
      tx_pend = 1;
    end
  endtask

  task automatic queue_dp(input [4:0] seq, input [3:0] ep, input dir_in, input integer len, input eob);
    begin
      out_dw0 = {dev_addr, 20'h0, 5'b01000};
      out_dw1 = 32'h0;
      out_dw1[4:0] = seq; out_dw1[6] = eob; out_dw1[7] = dir_in; out_dw1[11:8] = ep; out_dw1[31:16] = len;
      out_dw2 = 32'h0;
      out_has_dpp = 1;
      tx_dpp_len = len;
      tx_pend = 1;
    end
  endtask

  task automatic finish_dpp_crc();
    integer k;
    logic [31:0] c;
    begin
      c = 32'hffffffff;
      for (k = 0; k < tx_dpp_len; k = k + 1) c = crc32_byte(c, tx_dpp[k]);
      tx_dpp_crc = rev32(~c);
    end
  endtask

  task automatic send_in_dp(input [4:0] seq, input resend);
    integer k, n;
    begin
      if (!resend) begin
        n = lb_len[lb_rd];
        in_inflight_len = n;
        in_inflight_off = lb_rptr;
        in_inflight = 1;
        in_inflight_seq = seq;
        lb_rd = (lb_rd + 1) & 3;
        lb_cnt = lb_cnt - 1;
        lb_rptr = (lb_rptr + n) & 4095;
      end
      n = in_inflight_len;
      for (k = 0; k < n; k = k + 1) tx_dpp[k] = lb[(in_inflight_off + k) & 4095];
      queue_dp(seq, 1, 1, n, 0);
      finish_dpp_crc();
    end
  endtask

  // stream endpoint: the data of stream `sid` is 16 + 8 x sid bytes, byte i = sid * 31 + i * 7
  task automatic stream_dp(input integer sid);
    integer k, n;
    begin
      n = 16 + 8 * sid;
      for (k = 0; k < n; k = k + 1) tx_dpp[k] = sid * 31 + k * 7;
      queue_dp(sp_seq, 2, 1, n, 1);
      out_dw2[15:0] = (fault == 6'd18) ? 16'h0 : sid;
      finish_dpp_crc();
    end
  endtask

  // an ACK TP of the host on the stream endpoint (8.12.1.4.2)
  task automatic stream_ack(input [31:0] d1, input [31:0] d2);
    logic [15:0] sid;
    begin
      sid = d2[15:0];
      if (!configured) begin end
      else if (sid == 16'hfffe && d1[20:16] != 0 && !d2[27]) begin
        // Prime Pipe: every Active stream is Ready; NRDY(Prime) -> Idle, then a stream is proposed with an ERDY
        sp_ready = (sp_n == 1) ? 3'b001 : (sp_n == 2) ? 3'b011 : 3'b111;
        sp_state = 1; sp_erdy_due = 1;
        queue_tp(4'd2, 2, 1, 0, 0, 0);
        out_dw2[15:0] = 16'hfffe;
      end else if (sp_state == 3 && sid == sp_cs && d1[20:16] == 0 && !d1[6]) begin
        // the terminating ACK: the stream's Function Data is complete
        sp_ready[sp_cs - 1] = 0; sp_seq = d1[25:21]; sp_state = 1; sp_erdy_due = 1;
      end else if (sp_state == 2 && sid == 16'hffff && d1[20:16] == 0 && !d2[27]) begin
        sp_ready[sp_cs - 1] = 0; sp_state = 1; sp_erdy_due = 1;
      end else if ((sp_state == 1 || sp_state == 2) && sid >= 1 && sid <= sp_n && d1[20:16] != 0) begin
        // accepted proposal / host initiated Move Data
        sp_ready[sid - 1] = 1; sp_state = 3; sp_cs = sid;
        stream_dp(sid);
      end
    end
  endtask

  // ERDY(Stream n, NumP 1) for the first Ready stream (Idle -> Start Stream)
  task automatic stream_propose();
    begin
      sp_erdy_due = 0;
      if (fault == 6'd19) begin
        // defect: a data packet of Stream 1 although no stream was started (Idle)
        sp_cs = 1;
        stream_dp(1);
      end else if (sp_ready[0] || sp_ready[1] || sp_ready[2]) begin
        sp_cs = sp_ready[0] ? 1 : sp_ready[1] ? 2 : 3;
        sp_state = 2;
        queue_tp(4'd3, 2, 1, 5'd1, 0, 0);
        out_dw2[15:0] = sp_cs;
      end
    end
  endtask

  // one isochronous data packet: packet p of the interval iso_cur (a 64 byte packet and a 40 byte last packet, or one 64 byte last packet)
  task automatic iso_make_dp(input integer p);
    integer k, n;
    logic last;
    begin
      last = !iso_two || p == 1;
      n = (iso_two && p == 1) ? 40 : 64;
      for (k = 0; k < n; k = k + 1) tx_dpp[k] = iso_cur * 13 + k + (p << 7);
      queue_dp((fault == 6'd16 && p == 1) ? 5'd2 : p[4:0], 3, 1, n, (fault == 6'd17 && last) ? 1'b0 : last);
      finish_dpp_crc();
    end
  endtask

  task automatic bulk_out(input [31:0] d1, input bad);
    integer k, n;
    begin
      n = d1[31:16];
      if (bad) queue_tp(4'd1, 1, 0, 1, out_expect, 1);
      else if (d1[4:0] == out_expect) begin
        if (lb_cnt >= 4) begin
          out_nrdy = 1;
          queue_tp(4'd2, 1, 0, 0, 0, 0);
        end else begin
          for (k = 0; k < n; k = k + 1) lb[(lb_wptr + k) & 4095] = rx_dpp[k];
          lb_len[lb_wr] = n;
          lb_wr = (lb_wr + 1) & 3;
          lb_cnt = lb_cnt + 1;
          lb_wptr = (lb_wptr + n) & 4095;
          lb_ready_t = cyc + ECHO_DELAY;
          out_expect = out_expect + 5'd1;
          if (lb_cnt >= 4) out_nrdy = 1;
          queue_tp(4'd1, 1, 0, (lb_cnt >= 4) ? 5'd0 : 5'd1, out_expect, 0);
        end
      end
    end
  endtask

  task automatic bulk_in_req(input [4:0] seq, input [4:0] nump, input rty);
    begin
      if (configured) begin
        if (rty) begin
          if (in_inflight && in_inflight_seq == seq) send_in_dp(seq, 1);
        end else begin
          if (in_inflight && seq == in_inflight_seq + 5'd1) in_inflight = 0;
          if (nump != 0 && seq == in_next && !in_inflight) begin
            if (lb_cnt != 0 && cyc >= lb_ready_t) begin
              send_in_dp(seq, 0);
              in_next = seq + 5'd1;
            end else begin
              in_nrdy = 1;
              queue_tp(4'd2, 1, 1, 0, 0, 0);
            end
          end
        end
      end
    end
  endtask

  // handle the head of the receive queue (its payload, if any, is complete)
  task automatic proto_one();
    logic [31:0] d0, d1, d2;
    logic [6:0] a;
    logic [4:0] ty;
    logic [3:0] sub, ep;
    logic [4:0] seq, nump;
    logic       dir, rty, setup, bad, ok;
    integer     k, plen, off;
    logic [15:0] wlen, wval;
    logic [7:0] req;
    begin
      d0 = q0[q_rd]; d1 = q1[q_rd]; d2 = q2[q_rd];
      ty = d0[4:0]; a = d0[31:25];
      sub = d1[3:0]; ep = d1[11:8]; dir = d1[7]; rty = d1[6]; nump = d1[20:16]; seq = d1[25:21];
      setup = d1[15];
      bad = q_bad[q_rd];
      if (ty == 5'b00000) begin
        if (d0[8:5] == 4'd5) queue_lmp(4'd6, 23'h1, 32'h0);   // Port Configuration -> Port Configuration Response (accepted)
      end else if (ty == 5'b00100 && a == dev_addr) begin
        if (sub == 4'd1 && ep == 0) begin
          if (nump != 0) begin
            if (ctl_stage == 1) begin
              off = seq * 512;
              if (off > ctl_len) off = ctl_len;
              plen = ctl_len - off;
              if (plen > 512) plen = 512;
              for (k = 0; k < plen; k = k + 1) tx_dpp[k] = desc_byte(ctl_which, off + k);
              queue_dp(seq, 0, 0, plen, 0);
              finish_dpp_crc();
            end else if (ctl_stage == 0) queue_tp(4'd5, 0, 0, 0, 0, 0);
          end
        end else if (sub == 4'd1 && ep == 1 && dir) begin
          bulk_in_req(seq, nump, rty);
        end else if (sub == 4'd1 && ep == 2 && dir) begin
          stream_ack(d1, d2);
        end else if (sub == 4'd1 && ep == 3 && dir) begin
          // isochronous IN: the data packets of one service interval (8.12.6.1)
          if (configured && nump != 0 && seq == 0 && !rty) begin
            iso_cur = iso_n; iso_n = iso_n + 1; iso_two = (nump >= 2); iso_more = iso_two;
            iso_make_dp(0);
          end
        end else if (sub == 4'd7) begin
          // PING: PING_RESPONSE copying Direction and Endpoint Number (8.5.7)
          queue_tp(4'd8, (fault == 6'd15) ? 4'd2 : ep, dir, 0, 0, 0);
        end else if (sub == 4'd4 && ep == 0) begin
          if (ctl_stage == 0) queue_tp(4'd5, 0, 0, 0, 0, 0);
          else begin
            ctl_stage = 0;
            queue_tp(4'd1, 0, 0, 0, 5'd1, 0);
            if (addr_pending) begin addr_pending = 0; dev_addr = new_addr; end
          end
        end
      end else if (ty == 5'b01000 && a == dev_addr) begin
        if (setup && ep == 0) begin
          if (bad || d1[4:0] != 0 || d1[31:16] != 16'd8) queue_tp(4'd1, 0, 0, 1, 5'd0, 1);
          else begin
            req = rx_dpp[1]; wval = {rx_dpp[3], rx_dpp[2]}; wlen = {rx_dpp[7], rx_dpp[6]};
            ok = 1;
            ctl_len = 0; ctl_which = 0;
            if (rx_dpp[0] == 8'h80 && req == 8'd6) begin
              if (wval[15:8] == 8'd1) begin ctl_which = 1; ctl_len = 18; end
              else if (wval[15:8] == 8'd2) begin ctl_which = 2; ctl_len = 70; end
              else ok = 0;
              if (ctl_len > wlen) ctl_len = wlen;
            end else if (rx_dpp[0] == 8'h40 && req == 8'h51 && wval >= 16'd1 && wval <= 16'd3) begin
              // vendor request 51h (defined here): the Active streams 1..wValue of endpoint 2
              sp_n = wval; sp_ready = 0; sp_state = 0; sp_erdy_due = 0;
            end else if (rx_dpp[0] == 8'h00 && req == 8'd5) begin
              addr_pending = 1; new_addr = wval[6:0];
            end else if (rx_dpp[0] == 8'h00 && req == 8'd9) begin
              configured = (wval[7:0] != 0); sp_state = 0; sp_seq = 0; iso_n = 0; sp_erdy_due = 0; iso_more = 0;
              out_expect = 0; in_next = 0; in_inflight = 0; lb_cnt = 0; lb_rd = 0; lb_wr = 0; lb_wptr = 0; lb_rptr = 0; out_nrdy = 0; in_nrdy = 0;
            end else if (rx_dpp[0] == 8'h00 && (req == 8'h30 || req == 8'h31)) begin
            end else if (rx_dpp[0] == 8'h00 && req == 8'd3 && (wval == 16'd48 || wval == 16'd49)) begin
              // SET_FEATURE(U1_ENABLE / U2_ENABLE): the device may initiate U1 / U2 entry (9.4.9)
              if (wval == 16'd48) u1_en = 1; else u2_en = 1;
            end else if (rx_dpp[0] == 8'h01 && req == 8'd3 && wval == 16'h0) begin
              // SET_FEATURE(FUNCTION_SUSPEND): wIndex bit 9 = function remote wake enable
              func_wake_en = rx_dpp[5][1];
            end else ok = 0;
            if (!ok) begin
              ctl_stage = 0;
              queue_tp(4'd5, 0, 0, 0, 0, 0);
            end else begin
              if (wlen == 0) ctl_stage = 3;
              else if (rx_dpp[0][7]) ctl_stage = 1;
              else ctl_stage = 2;
              queue_tp(4'd1, 0, 0, 1, 5'd1, 0);
            end
          end
        end else if (ep == 0 && ctl_stage == 2) begin
          if (bad) queue_tp(4'd1, 0, 0, 1, d1[4:0], 1);
          else queue_tp(4'd1, 0, 0, 1, d1[4:0] + 5'd1, 0);
        end else if (ep == 1 && !dir && configured) begin
          bulk_out(d1, bad);
        end
      end
      q_rd = (q_rd + 1) & 3;
      q_n = q_n - 1;
      local_free = local_free + 1;
      push_lc(LC_LCRD0 | tx_cred_idx);
      tx_cred_idx = tx_cred_idx + 2'd1;
      if (fault == 6'd2 && !fault2_done && configured) begin
        fault2_done = 1;
        push_lc(LC_LCRD0 | tx_cred_idx);
        tx_cred_idx = tx_cred_idx + 2'd1;
      end
    end
  endtask

  // ---- link layer ----
  task automatic enter_u0(input rec);
    integer k;
    begin
      st = S_U0;
      t_st = cyc;
      u_len = 0; u_idx = 0;
      rx_act_t = cyc; last_tx_t = cyc; pend_t = cyc; traffic_t = cyc;
      pend_go = 0; wake_init = 0;
      if (!rec) begin
        tx_seq = 0; rx_seq = 0; out_valid = 0; q_rd = 0; q_wr = 0; q_n = 0; local_free = 4; ctl_stage = 0; in_inflight = 0; tx_pend = 0; need_tx = 0;
      end
      remote_credit = 0; tx_cred_idx = 0; rx_cred_idx = 0; got_adv = 0; got_cred = 0; rx_bad = 0; hp_fail = 0; pm_state = 0; want_rec = 0;
      dpp_follow = 0; out_taken = 0;
      lcq_n = 0;
      push_lc(LC_GOOD0 | {8'h00, (rx_seq - 3'd1)});
      for (k = 0; k < local_free; k = k + 1) push_lc(LC_LCRD0 | k);
      tx_cred_idx = local_free;
      if (!ever_u0) queue_lmp(4'd4, 23'h1, 32'h0002_0004);   // Port Capability: Gen 1, 4 header buffers, upstream-capable only
      ever_u0 = 1;
    end
  endtask

  task automatic on_hp();
    logic [15:0] c, w;
    integer k;
    logic crc16_ok, crc5_ok;
    logic [2:0] seq;
    begin
      c = 16'hffff;
      for (k = 0; k < 12; k = k + 1) c = crc16_byte(c, rxh[k]);
      crc16_ok = ({rxh[13], rxh[12]} == rev16(~c));
      w = {rxh[15], rxh[14]};
      crc5_ok = (w[15:11] == crc5_field(w[10:0]));
      seq = w[2:0];
      rx_act_t = cyc;
      traffic_t = cyc;
      if (!crc16_ok || !crc5_ok) begin
        if (!rx_bad) begin
          hp_fail = hp_fail + 1;
          if (hp_fail >= 3) want_rec = 1;
          else begin push_lc(LC_LBAD); rx_bad = 1; end
        end
      end else if (!rx_bad) begin
        if (seq != rx_seq || local_free == 0 || q_n >= 4) want_rec = 1;
        else begin
          hp_fail = 0;
          push_lc(LC_GOOD0 | {8'h00, rx_seq});
          rx_seq = rx_seq + 3'd1;
          local_free = local_free - 1;
          q0[q_wr] = {rxh[3], rxh[2], rxh[1], rxh[0]};
          q1[q_wr] = {rxh[7], rxh[6], rxh[5], rxh[4]};
          q2[q_wr] = {rxh[11], rxh[10], rxh[9], rxh[8]};
          q_dp[q_wr] = (rxh[0][4:0] == 5'b01000);
          q_ready[q_wr] = !(rxh[0][4:0] == 5'b01000);
          q_bad[q_wr] = 0;
          q_wr = (q_wr + 1) & 3;
          q_n = q_n + 1;
        end
      end
    end
  endtask

  task automatic on_dpp_event();
    integer k, n;
    logic [31:0] c;
    begin
      p_i = (q_wr + 3) & 3;
      if (q_n > 0 && q_dp[p_i] && !q_ready[p_i]) begin
        q_ready[p_i] = 1;
        n = rx_dpp_n - 4;
        q_bad[p_i] = !rx_dpp_end_ok || (rx_dpp_n < 4) || (n != q1[p_i][31:16]);
        if (!q_bad[p_i]) begin
          c = 32'hffffffff;
          for (k = 0; k < n; k = k + 1) c = crc32_byte(c, rx_dpp[k]);
          if ({rx_dpp[n + 3], rx_dpp[n + 2], rx_dpp[n + 1], rx_dpp[n]} != rev32(~c)) q_bad[p_i] = 1;
        end
      end
    end
  endtask

  // the function returns to the default state (Hot Reset, Warm Reset); fault 11 forgets the address and a pending ERDY
  task automatic reset_function();
    begin
      if (fault != 6'd11) begin
        dev_addr = 0; new_addr = 0; addr_pending = 0; in_nrdy = 0;
        lb_cnt = 0; lb_rd = 0; lb_wr = 0; lb_wptr = 0; lb_rptr = 0;
      end
      configured = 0; ctl_stage = 0; out_expect = 0; in_next = 0; in_inflight = 0; out_nrdy = 0;
      func_wake_en = 0; wake_notif_pend = 0; u1_en = 0; u2_en = 0; sp_state = 0; sp_seq = 0; iso_n = 0; sp_erdy_due = 0; iso_more = 0;
    end
  endtask

  // answer an LGO_U1 / LGO_U2 / LGO_U3 of the host: LAU when every packet is acknowledged and nothing is pending, else LXU (7.2.4.2.2, 7.2.4.2.4)
  task automatic answer_go(input [1:0] ux);
    begin
      if (ux == 2'd3 || (q_n == 0 && !out_valid && !tx_pend && local_free == 4 && remote_credit == 4 && got_adv && got_cred && lcq_n == 0)) begin
        push_lc(LC_LAU);
        pm_state = 1; pm_t = cyc; pm_ux = ux;
      end else push_lc(LC_LXU);
    end
  endtask

  task automatic on_lc();
    logic [15:0] w;
    logic [10:0] info;
    logic [2:0] n;
    integer cls, ty;
    begin
      w = {rxl[1], rxl[0]};
      if ({rxl[3], rxl[2]} == w && w[15:11] == crc5_field(w[10:0]) && w[6:4] == 3'b000) begin
        info = w[10:0];
        cls = info[10:9]; ty = info[8:7];
        rx_act_t = cyc;
        if (cls == 0 && ty == 0) begin
          n = info[2:0];
          if (!got_adv) begin
            got_adv = 1;
            if (out_valid) begin
              if (n == out_seq) out_valid = 0;
              else begin need_tx = 1; out_resent = 1; end
            end
            pend_t = cyc;
          end else if (out_valid && n == out_seq) begin
            out_valid = 0;
          end else want_rec = 1;
        end else if (cls == 0 && ty == 1) begin
          if (!got_adv) want_rec = 1;
          else if (info[1:0] != rx_cred_idx) want_rec = 1;
          else begin
            rx_cred_idx = rx_cred_idx + 2'd1;
            got_cred = 1;
            if (remote_credit < 4) remote_credit = remote_credit + 1;
          end
        end else if (cls == 0 && ty == 2) begin
          rx_bad = 0;
        end else if (cls == 0 && ty == 3) begin
          push_lc_front(LC_LRTY);
          if (out_valid) begin need_tx = 1; out_resent = 1; end
        end else if (cls == 1 && ty == 0) begin
          if (pm_state == 0) answer_go(info[1:0]);
          else if (pm_state == 4) begin
            // concurrent requests: the upstream port waits for the LXU of the downstream port and then answers (7.2.4.2.5)
            pend_go = 1; pend_go_ux = info[1:0];
          end
        end else if (cls == 1 && ty == 1) begin
          // LAU: our device-initiated request is accepted; one LPMA, then the low power state
          if (pm_state == 4) begin
            push_lc(LC_LPMA);
            pm_state = 5;
          end
        end else if (cls == 1 && ty == 2) begin
          // LXU: our request is rejected
          if (pm_state == 4) begin
            pm_state = 0;
            traffic_t = cyc;
            if (pend_go) begin
              pend_go = 0;
              answer_go(pend_go_ux[1:0]);
            end
          end
        end else if (cls == 1 && ty == 3) begin
          if (pm_state == 1) pm_state = 3;
        end
      end
    end
  endtask

  // one received symbol: descramble, training-set detection, packet parser
  task automatic rx_symbol(input k, input [7:0] d);
    logic [7:0] dv;
    integer j;
    logic is_ts1, is_ts2, act_state;
    begin
      for (j = 0; j < 15; j = j + 1) tsr[j] = tsr[j + 1];
      tsr[15] = {k, d};
      dv = d;
      if (k && d == K_COM) r_lfsr = 16'hffff;
      else if (k && d == K_SKP) begin end
      else begin
        if (!k) dv = d ^ lfsr_mask(r_lfsr);
        r_lfsr = lfsr_adv(r_lfsr);
      end
      is_ts1 = (tsr[0] == {1'b1, K_COM}) && (tsr[1] == {1'b1, K_COM}) && (tsr[2] == {1'b1, K_COM}) && (tsr[3] == {1'b1, K_COM}) && (tsr[4] == 9'h000);
      is_ts2 = is_ts1;
      for (j = 6; j < 16; j = j + 1) begin
        if (tsr[j] != {1'b0, 8'h4a}) is_ts1 = 0;
        if (tsr[j] != {1'b0, 8'h45}) is_ts2 = 0;
      end
      if (is_ts1 || is_ts2) begin
        act_state = (st == S_POLL_ACT || st == S_REC_ACT);
        if (ts_seen_any && ts_last_lf == tsr[5][7:0] && (act_state || ts_last_two == is_ts2)) ts_consec = ts_consec + 1;
        else begin ts_consec = 1; first_seen = 1; after_first = 0; end
        if ((st == S_POLL_CFG || st == S_REC_CFG) && !is_ts2) begin ts_consec = 0; first_seen = 0; end
        if (st == S_HOT_ACT && is_ts2) begin
          if (tsr[5][0] == 1'b0) hot_clean_seen = hot_clean_seen + 1;
          else hot_clean_seen = 0;
        end
        ts_seen_any = 1; ts_last_lf = tsr[5][7:0]; ts_last_two = is_ts2;
        idle_consec = 0;
        if (st == S_U0) want_rec = 1;
      end
      case (rp_st)
        0: begin
          if (k) begin
            if (d == K_SHP || d == K_SLC || d == K_SDP) begin rp_st = 1; rp_cnt = 1; rp_kind = d; end
          end else if (dv == 8'h00 && (st == S_POLL_IDLE || st == S_REC_IDLE || st == S_HOT_EXIT)) begin
            idle_consec = idle_consec + 1;
            if (idle_consec == 1) begin first_seen = 1; after_first = 0; end
          end
        end
        1: begin
          if (k && ((rp_cnt < 3 && d == rp_kind) || (rp_cnt == 3 && d == K_EPF))) begin
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 4) begin
              rp_cnt = 0;
              if (rp_kind == K_SHP) rp_st = 2;
              else if (rp_kind == K_SLC) rp_st = 3;
              else begin rp_st = 4; rx_dpp_n = 0; end
            end
          end else rp_st = 0;
        end
        2: begin
          if (k) begin if (d != K_SKP) rp_st = 0; end
          else begin
            rxh[rp_cnt] = dv;
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 16) begin ev_hp = 1; rp_st = 0; end
          end
        end
        3: begin
          if (k) begin if (d != K_SKP) rp_st = 0; end
          else begin
            rxl[rp_cnt] = dv;
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 4) begin ev_lc = 1; rp_st = 0; end
          end
        end
        4: begin
          if (k) begin
            if (d == K_END || d == K_EDB) begin rp_st = 5; rp_cnt = 1; rp_kind = d; end
            else if (d != K_SKP) rp_st = 0;
          end else begin
            if (rx_dpp_n < 1028) rx_dpp[rx_dpp_n] = dv;
            rx_dpp_n = rx_dpp_n + 1;
          end
        end
        5: begin
          if (k && ((rp_cnt < 3 && d == rp_kind) || (rp_cnt == 3 && d == K_EPF))) begin
            rp_cnt = rp_cnt + 1;
            if (rp_cnt == 4) begin ev_dpp = 1; rx_dpp_end_ok = (rp_kind == K_END); rp_st = 0; end
          end else rp_st = 0;
        end
        default: rp_st = 0;
      endcase
    end
  endtask

  // U0: pick and emit the next unit
  task automatic emit_u0();
    integer nxt;
    logic bad;
    logic [2:0] sq;
    begin
      nxt = U_IDLE;
      if (u_idx >= u_len) begin
        if (dpp_follow) begin
          dpp_follow = 0;
          nxt = U_DPP;
        end else if (skp_y >= 354) begin
          skp_y = skp_y - 354;
          nxt = U_SKP;
        end else if (lcq_n > 0) begin
          pop_lc();
          lcw_w = {crc5_field(lc_info), lc_info};
          lc_lo = lcw_w[7:0]; lc_hi = lcw_w[15:8];
          nxt = U_LC;
          last_tx_t = cyc;
        end else if (pm_state == 3 || pm_state == 5) begin
          // LPMA received (responder) or sent (initiator): enter the low power state
          pm_state = 0;
          ux_kind = pm_ux;
          st = S_UX_ENTER; t_st = cyc; pd_wait = 0; u_len = 0; u_idx = 0;
          nxt = U_IDLE;
        end else if (pm_state == 1) begin
          if (cyc - pm_t > 4000) pm_state = 3;   // PM_ENTRY_TIMER: LPMA lost, enter anyway
        end else if (pm_state == 0 && (((DEV_PM_UX == 2) ? u2_en : u1_en) || fault == 6'd14) && !dev_pm_done && DEV_PM_IDLE != 0 && configured
                     && ((q_n == 0 && !out_valid && !tx_pend && lcq_n == 0 && local_free == 4 && remote_credit == 4 && got_adv && got_cred && cyc - traffic_t >= DEV_PM_IDLE)
                         || (fault == 6'd10 && !fault10_done && out_valid && got_adv && lcq_n == 0))) begin
          // device-initiated low power entry request (7.2.4.2.2); fault 10 asks while a header packet is still unacknowledged, fault 6 asks for U3
          if (fault == 6'd10) fault10_done = 1;
          dev_pm_done = 1;
          pm_ux = (fault == 6'd6) ? 3 : (fault == 6'd10) ? 1 : (fault == 6'd14) ? 2 : DEV_PM_UX;
          push_lc(LC_GO1 + pm_ux - 1);
          pm_state = 4; pm_t = cyc;
        end else if (pm_state == 4) begin
          if (cyc - pm_t > 3000) want_rec = 1;   // PM_LC_TIMER
        end else if (iso_more && !tx_pend && !out_valid && got_adv && remote_credit > 0) begin
          iso_more = 0;
          iso_make_dp(1);
        end else if (sp_erdy_due && sp_state == 1 && !tx_pend && !out_valid && got_adv && remote_credit > 0) begin
          stream_propose();
        end else if (got_adv && !out_valid && tx_pend && (remote_credit > 0)) begin
          sq = tx_seq;
          if (fault == 6'd3 && !fault3_done && configured && out_dw0[4:0] == 5'b01000) begin
            sq = sq + 3'd1;
            fault3_done = 1;
          end
          out_seq = sq;
          tx_seq = sq + 3'd1;
          out_valid = 1; out_resent = 0; out_taken = 1;
          remote_credit = remote_credit - 1;
          tx_pend = 0;
          bad = (fault == 6'd1 && !fault1_done && configured && out_dw0[4:0] == 5'b01000 && out_dw1[7]);
          if (bad) fault1_done = 1;
          build_hp(out_dw0, out_dw1, out_dw2, sq, 1'b0, bad);
          nxt = U_HP;
          last_tx_t = cyc; pend_t = cyc;
          dpp_follow = out_has_dpp;
        end else if (got_adv && out_valid && need_tx && (out_taken || remote_credit > 0)) begin
          if (!out_taken) begin remote_credit = remote_credit - 1; out_taken = 1; end
          need_tx = 0;
          build_hp(out_dw0, out_dw1, out_dw2, out_seq, 1'b1, 1'b0);
          nxt = U_HP;
          last_tx_t = cyc; pend_t = cyc;
          dpp_follow = out_has_dpp;
        end else if (cyc - last_tx_t >= 5000) begin
          lcw_w = {crc5_field(LC_LUP), LC_LUP};
          lc_lo = lcw_w[7:0]; lc_hi = lcw_w[15:8];
          nxt = U_LC;
          last_tx_t = cyc;
        end
      end
      emit(nxt);
    end
  endtask

  // ---- reset values ----
  initial begin
    reset_n = 1'b0; power_down = 4'd2; tx_data = 8'h00; tx_data_k = 1'b0; tx_elec_idle = 1'b1; tx_detect_rx = 1'b0; rx_termination = 1'b0; rx_polarity = 1'b0;
    st = S_RST; cyc = 0; t_st = 0; o_rst = 0; o_pd = 4'd2; o_txei = 1; o_txdet = 0; o_term = 0; pd_wait = 0; det_state = 0;
    u_type = U_NONE; u_idx = 0; u_len = 0; t_lfsr = 16'hffff; r_lfsr = 16'hffff; skp_y = 0; rp_st = 0; rp_cnt = 0; rp_kind = 0;
    dev_addr = 0; new_addr = 0; addr_pending = 0; configured = 0; ctl_stage = 0; ctl_which = 0; ctl_len = 0;
    out_expect = 0; in_next = 0; lb_cnt = 0; lb_rd = 0; lb_wr = 0; lb_wptr = 0; lb_rptr = 0; in_inflight = 0; out_nrdy = 0; in_nrdy = 0;
    in_inflight_seq = 0; in_inflight_len = 0; in_inflight_off = 0;
    sp_state = 0; sp_cs = 0; sp_n = 0; iso_n = 0; iso_cur = 0; sp_ready = 0; sp_seq = 0; sp_erdy_due = 0; iso_more = 0; iso_two = 0;
    fault1_done = 0; fault2_done = 0; fault3_done = 0; fault4_done = 0; fault5_done = 0; ever_u0 = 0;
    tx_linkfn = 0; tx_ts_bad = 0; tx_dpp_len = 0; tx_dpp_crc = 0; lcq_n = 0; ux_kind = 0; n_ts2 = 0;
    ev_hp = 0; ev_lc = 0; ev_dpp = 0; rx_dpp_end_ok = 0; ts_seen_any = 0; ts_consec = 0; first_seen = 0; after_first = 0; idle_consec = 0;
    lf_ph = 0; lf_tx_n = 0; lf_rx_n = 0; lf_rx_len = 0; lf_sent_at_first = 0; lf_rx_prev = 0; tseq_n = 0; ux_exit_len = 0; ux_t = 0; lfps_now = 0;
    tx_seq = 0; rx_seq = 0; out_seq = 0; out_valid = 0; out_has_dpp = 0; out_resent = 0; out_taken = 0; need_tx = 0; dpp_follow = 0; tx_pend = 0;
    remote_credit = 0; local_free = 4; hp_fail = 0; tx_cred_idx = 0; rx_cred_idx = 0; got_adv = 0; got_cred = 0; rx_bad = 0; want_rec = 0;
    rx_act_t = 0; last_tx_t = 0; pend_t = 0; pm_state = 0; pm_ux = 0; pm_t = 0; lc_info = 0; lcw_w = 0; q_rd = 0; q_wr = 0; q_n = 0; p_i = 0;
    out_dw0 = 0; out_dw1 = 0; out_dw2 = 0; lc_lo = 0; lc_hi = 0; ts_last_lf = 0; ts_last_two = 0; rx_dpp_n = 0;
    traffic_t = 0; lb_ready_t = 0; pend_go_ux = 0; pend_go = 0; func_wake_en = 0; wake_init = 0; exit_peer_seen = 0; wake_notif_pend = 0; dev_pm_done = 0; u1_en = 0; u2_en = 0;
    fault6_done = 0; fault7_done = 0; fault8_done = 0; fault9_done = 0; fault10_done = 0;
    hot_sent = 0; hot_clean_seen = 0; hot_clean_sent = 0; warm_armed = 1;
  end

  // ---- main sequential logic ----
  integer st_prev;
  logic dbg;
  initial begin st_prev = -1; dbg = $test$plusargs("DBG"); end
  always @(posedge pclk) begin
    cyc = cyc + 1;
    if (dbg && st != st_prev) begin $display("DBG cyc=%0d st %0d -> %0d pd=%0d ux=%0d", cyc, st_prev, st, o_pd, ux_kind); st_prev = st; end
    ev_hp = 0; ev_lc = 0; ev_dpp = 0;
    lfps_now = !rx_elec_idle && !rx_valid;
    if (lfps_now) lf_rx_len = lf_rx_len + 1;
    else begin
      if (lf_rx_prev && st == S_POLL_LFPS && lf_rx_len >= 100 && lf_rx_len <= 1500) begin
        if (lf_rx_n == 0) lf_sent_at_first = lf_tx_n;
        lf_rx_n = lf_rx_n + 1;
      end
      lf_rx_len = 0;
    end
    lf_rx_prev = lfps_now;
    if (rx_valid) rx_symbol(rx_data_k, rx_data);
    else rp_st = 0;
    if (ev_dpp) on_dpp_event();
    if (!lfps_now) warm_armed = 1;
    else if (WARM_DET != 0 && warm_armed && lf_rx_len >= ((fault == 6'd13) ? WARM_DET * 8 : WARM_DET)
             && (st == S_POLL_LFPS || st == S_POLL_EQ || st == S_POLL_ACT || st == S_POLL_CFG || st == S_POLL_IDLE || st == S_U0
                 || st == S_REC_ACT || st == S_REC_CFG || st == S_REC_IDLE || st == S_HOT_ACT || st == S_HOT_EXIT)) begin
      // Warm Reset detected: reset the function and the port configuration, answer with LFPS (P0), then Rx.Detect
      warm_armed = 0;
      reset_function();
      ever_u0 = 0; dev_pm_done = 0; u1_en = 0; u2_en = 0; pm_state = 0; want_rec = 0;
      st = S_WARM; t_st = cyc; u_len = 0; u_idx = 0; pd_wait = 0;
    end
    tx_data <= 8'h00;
    tx_data_k <= 1'b0;
    case (st)
      S_RST: begin
        o_rst = (cyc >= 16);
        o_pd = 4'd2; o_txei = 1; o_txdet = 0; o_term = 1;
        if (cyc == 40) begin st = S_RXD_A; t_st = cyc; det_state = 0; end
      end
      S_RXD_Q: begin
        o_txei = 1; o_txdet = 0;
        if (cyc - t_st >= QUIET) begin st = S_RXD_A; t_st = cyc; det_state = 0; end
      end
      S_RXD_A: begin
        o_txei = 1;
        case (det_state)
          0: begin o_txdet = 1; det_state = 1; end
          1: if (phy_status) begin
               o_txdet = 0;
               det_state = (rx_status == 3'b011) ? 3 : 4;
             end
          3: begin o_pd = 4'd0; det_state = 5; end
          4: begin st = S_RXD_Q; t_st = cyc; end
          5: if (phy_status) begin
               lf_tx_n = 0; lf_rx_n = 0; lf_sent_at_first = 0; lf_ph = 0;
               go_state(S_POLL_LFPS);
             end
          default: ;
        endcase
      end
      S_POLL_LFPS: begin
        o_txei = 1;
        o_txdet = (lf_ph < 500);
        if (lf_ph == 500) lf_tx_n = lf_tx_n + 1;
        lf_ph = lf_ph + 1;
        if (lf_ph >= 5000) lf_ph = 0;
        if (lf_tx_n >= 16 && lf_rx_n >= 2 && lf_tx_n >= lf_sent_at_first + 4 && lf_ph > 500) begin
          o_txdet = 0;
          tseq_n = 0;
          go_state(S_POLL_EQ);
          o_txei = 0;
          emit(U_TSEQ);
          tseq_n = 1;
        end
      end
      S_POLL_EQ: begin
        o_txei = 0; o_txdet = 0;
        if (u_idx >= u_len && tseq_n >= TSEQ_SETS) begin
          go_state(S_POLL_ACT); skp_y = 0;
          emit(U_TS1);
        end else begin
          if (u_idx >= u_len) tseq_n = tseq_n + 1;
          emit(U_TSEQ);
        end
      end
      S_POLL_ACT: begin
        o_txei = 0; o_txdet = 0;
        tx_linkfn = 0;
        if (u_idx >= u_len && ts_consec >= 8) begin
          go_state(S_POLL_CFG);
          emit(U_TS2);
        end else if (u_idx >= u_len && skp_y >= 354) begin skp_y = skp_y - 354; emit(U_SKP); end
        else emit(U_TS1);
      end
      S_POLL_CFG: begin
        o_txei = 0;
        tx_linkfn = 0;
        if (u_idx >= u_len && ts_consec >= 8 && after_first >= 16) begin
          go_state(S_POLL_IDLE);
          emit(U_IDLE);
        end else if (u_idx >= u_len && skp_y >= 354) begin skp_y = skp_y - 354; emit(U_SKP); end
        else begin
          if (u_idx >= u_len) begin
            n_ts2 = n_ts2 + 1;
            tx_ts_bad = (fault == 6'd5 && n_ts2 == 2 && !fault5_done);
            if (tx_ts_bad) fault5_done = 1;
            if (first_seen) after_first = after_first + 1;
          end
          emit(U_TS2);
        end
      end
      S_POLL_IDLE, S_REC_IDLE, S_HOT_EXIT: begin
        o_txei = 0;
        if (u_idx >= u_len && idle_consec >= 8 && after_first >= 16) begin
          if (st == S_HOT_EXIT) begin
            reset_function();
            enter_u0(0);
            emit_u0();
          end else if (ts_last_lf[0] && ever_u0) begin
            // the TS2 ordered sets of the Configuration substate carried the Reset bit: Hot Reset (7.5.12)
            hot_sent = 0; hot_clean_seen = 0; hot_clean_sent = 0;
            go_state(S_HOT_ACT);
            tx_linkfn = 8'h01;
            emit(U_TS2);
            hot_sent = 1;
          end else begin
            enter_u0(st == S_REC_IDLE);
            emit_u0();
          end
        end else if (u_idx >= u_len && skp_y >= 354) begin skp_y = skp_y - 354; emit(U_SKP); end
        else begin
          if (u_idx >= u_len && first_seen) after_first = after_first + 1;
          emit(U_IDLE);
        end
      end
      S_HOT_ACT: begin
        o_txei = 0; o_txdet = 0;
        if (u_idx >= u_len && hot_sent >= 16 && hot_clean_seen >= 2 && hot_clean_sent >= 4) begin
          go_state(S_HOT_EXIT);
          emit(U_IDLE);
        end else if (u_idx >= u_len && skp_y >= 354) begin skp_y = skp_y - 354; emit(U_SKP); end
        else begin
          if (u_idx >= u_len) begin
            // TS2 ordered sets with the Reset bit while the reset is performed, then without (fault 12: only four with)
            tx_linkfn = (hot_sent < ((fault == 6'd12) ? 4 : 18)) ? 8'h01 : 8'h00;
            hot_sent = hot_sent + 1;
            if (hot_clean_seen > 0 && tx_linkfn == 8'h00) hot_clean_sent = hot_clean_sent + 1;
          end
          emit(U_TS2);
        end
      end
      S_WARM: begin
        // Warm Reset: keep asserting LFPS until the downstream LFPS ends, then Rx.Detect (6.9.3)
        o_txei = 1; o_txdet = !pd_wait;
        if (!pd_wait && !lfps_now && cyc - t_st > 8) begin
          o_txdet = 0; o_pd = 4'd2; pd_wait = 1;
        end
        if (pd_wait && phy_status) begin
          pd_wait = 0;
          st = S_RXD_Q; t_st = cyc;
        end
      end
      S_REC_ACT: begin
        o_txei = 0; o_txdet = 0;
        tx_linkfn = 0;
        if (u_idx >= u_len && ts_consec >= 8) begin
          go_state(S_REC_CFG);
          emit(U_TS2);
        end else if (u_idx >= u_len && skp_y >= 354) begin skp_y = skp_y - 354; emit(U_SKP); end
        else emit(U_TS1);
      end
      S_REC_CFG: begin
        o_txei = 0;
        tx_linkfn = 0;
        if (u_idx >= u_len && ts_consec >= 8 && after_first >= 16) begin
          go_state(S_REC_IDLE);
          emit(U_IDLE);
        end else if (u_idx >= u_len && skp_y >= 354) begin skp_y = skp_y - 354; emit(U_SKP); end
        else begin
          if (u_idx >= u_len && first_seen) after_first = after_first + 1;
          emit(U_TS2);
        end
      end
      S_U0: begin
        o_txei = 0; o_txdet = 0;
        if (ev_lc) on_lc();
        if (ev_hp) on_hp();
        if (u_idx >= u_len && want_rec) begin
          want_rec = 0;
          go_state(S_REC_ACT);
          skp_y = 0;
          emit(U_TS1);
        end else begin
          if (u_idx >= u_len) begin
            if (cyc - rx_act_t > 500000) want_rec = 1;
            if (out_valid && cyc - pend_t > 5000) want_rec = 1;
            if (wake_notif_pend && got_adv && got_cred && !tx_pend && !out_valid && q_n == 0 && pm_state == 0) begin
              // FUNCTION_WAKE device notification TP (Table 8-19): sub-type DEV_NOTIFICATION, type 1, interface 0
              wake_notif_pend = 0;
              out_dw0 = {dev_addr, 20'h0, 5'b00100};
              out_dw1 = 32'h0;
              out_dw1[3:0] = 4'd6; out_dw1[7:4] = 4'd1;
              out_dw2 = 32'h0;
              out_has_dpp = 0;
              tx_pend = 1;
            end else if (q_n > 0 && q_ready[q_rd] && !tx_pend && !out_valid) proto_one();
            else if (!tx_pend && !out_valid && q_n == 0 && lcq_n == 0 && pm_state == 0) begin
              if (in_nrdy && lb_cnt != 0 && cyc >= lb_ready_t) begin
                in_nrdy = 0;
                queue_tp(4'd3, 1, 1, 1, 0, 0);
              end else if (out_nrdy && lb_cnt < 4) begin
                out_nrdy = 0;
                queue_tp(4'd3, 1, 0, 1, 0, 0);
              end
            end
          end
          emit_u0();
        end
      end
      S_UX_ENTER: begin
        // electrical idle first, then the PowerDown change (PIPE: TxElecIdle before leaving P0, receiver idle before P2)
        o_txei = 1; o_txdet = 0;
        if (!pd_wait && lfps_now && lf_rx_len >= 150) begin
          // the host's exit LFPS arrived before the PHY left P0: answer at once (the link is logically in Ux)
          st = S_UX_EXIT; t_st = cyc;
          ux_exit_len = (ux_kind == 1) ? 600 : 40500;
        end else if (!pd_wait && cyc - t_st >= 4 && rx_elec_idle) begin
          o_pd = (ux_kind == 1) ? 4'd1 : (ux_kind == 2) ? 4'd2 : 4'd3;
          pd_wait = 1;
        end
        if (pd_wait && phy_status) begin
          pd_wait = 0;
          st = S_UX; t_st = cyc; ux_t = cyc;
        end
      end
      S_UX: begin
        o_txei = 1; o_txdet = 0;
        if (!pd_wait && lfps_now && lf_rx_len >= 150) begin
          // exit LFPS from the host: P0 first (LFPS and training are sent in P0), then answer
          o_pd = 4'd0; pd_wait = 1;
        end
        if (pd_wait && phy_status) begin
          pd_wait = 0;
          if (o_pd == 4'd0) begin
            st = S_UX_EXIT; t_st = cyc; exit_peer_seen = 0;
            ux_exit_len = (ux_kind == 1) ? ((fault == 6'd4 && !fault4_done) ? 200 : 600) : (wake_init && fault == 6'd8) ? 20000 : 40500;
            if (ux_kind == 1 && fault == 6'd4) fault4_done = 1;
          end
        end
        if (U2_TIMEOUT != 0 && ux_kind == 1 && cyc - ux_t >= U2_TIMEOUT && !pd_wait && !lfps_now) begin
          o_pd = 4'd2; pd_wait = 1; ux_kind = 2;
        end
        // device-initiated exit / wakeup: P0 first, then the LFPS handshake as initiator (7.2.4.2.7)
        if (!pd_wait && !lfps_now && !wake_init && o_pd != 4'd0) begin
          if ((DEV_WAKE != 0 && ux_kind != 3 && in_nrdy && lb_cnt != 0 && cyc >= lb_ready_t && (ux_kind != 1 || cyc - ux_t >= 1500))
              || (fault == 6'd7 && !fault7_done && DEV_WAKE != 0 && ux_kind == 1)) begin
            if (fault == 6'd7) fault7_done = 1;
            o_pd = 4'd0; pd_wait = 1; wake_init = 1;
          end else if (U3_WAKE != 0 && ux_kind == 3 && (func_wake_en || fault == 6'd9) && cyc - ux_t >= U3_WAKE) begin
            o_pd = 4'd0; pd_wait = 1; wake_init = 1; wake_notif_pend = 1;
          end
        end
      end
      S_UX_EXIT: begin
        o_txei = 1; o_txdet = 1;
        if (lfps_now) exit_peer_seen = 1;
        if (cyc - t_st >= ux_exit_len && (!wake_init || exit_peer_seen)) begin
          o_txdet = 0; o_txei = 0;
          wake_init = 0;
          skp_y = 0;
          go_state(S_REC_ACT);
          emit(U_TS1);
        end
      end
      default: begin
        o_txei = 1; o_txdet = 0;
      end
    endcase
    reset_n <= o_rst;
    power_down <= o_pd;
    tx_elec_idle <= o_txei;
    tx_detect_rx <= o_txdet;
    rx_termination <= o_term;
    rx_polarity <= 1'b0;
  end
endmodule
