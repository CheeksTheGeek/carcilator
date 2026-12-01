// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Device-side eUSB2 port (eUSPh / eUSPn): Port Reset (XeSE1) detection, Port / Repeater Configuration acknowledge, the control message and
// RAP receiver with the V2.0 register file, L1 / L2 state, Remote Wake and Resume. The RTL twin of the Rust `EusbPort`
// (crates/usb/src/eusb2_sim.rs). One tick = a quarter of a FS UI (TICK_PS = 20833; the bench computes its time as n * 62500 / 3 ps).
//   a (bench -> RTL): [0] eD+ driven by the host [1] eD- driven by the host [2] native mode [3] Remote Wake request
//   b (RTL -> bench): [0] dp_oe [1] dp_d [2] dm_oe [3] dm_d [7:4] state (0 Default 1 L0 2 L1 3 L2 4 Wake 5 Resume) [8] CM received
//                     [12:9] CM [13] CM acknowledged [14] XeSE1 [15] RAP write done [23:16] register after the write
// fault: 1 ACK to a CM with wrong parity (EUSB-6), 2 NACK to a good CM.Reset (EUSB-6), 3 the ACK of CM.Reset one clock late (EUSB-6),
//        4 the ACK 62 ns after the clock edge (EUSB-3), 5 RAP read turnaround of 2 clocks (EUSB-20), 6 RAP read returns the wrong data
//        (EUSB-22), 7 the read-only register 0 is writable (EUSB-22), 8 Port Reset clears the Data Rate register (EUSB-22), 9 SOWake of
//        1X after CM.L2 (EUSB-14), 11 the turnaround is 65 clocks (EUSB-20).
`timescale 1ps/1ps

module eusb2_port #(
  parameter int TICK_PS = 20833
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  localparam logic [3:0] ST_DEFAULT = 4'd0, ST_L0 = 4'd1, ST_L1 = 4'd2, ST_L2 = 4'd3, ST_WAKE = 4'd4, ST_RESUME = 4'd5;

  wire i_dp = a[0];
  wire i_dm = a[1];
  wire i_native = a[2];
  wire i_wake = a[3];

  logic p_dp, p_dm, configured, scm8, ack_en, rap, cfg_line, cfg_ack, wk_k, strobe_seen;
  logic dp_oe, dp_d, dm_oe, dm_d;
  logic [3:0] st;
  logic [1:0] rx;      // 0 idle 1 gap 2 clock
  logic [1:0] op;
  logic [5:0] addr;
  logic [7:0] rd;
  logic [63:0] bits;
  logic [7:0] regs [0:63];
  int se1, kc, idle_cnt, turn, ackdly, cfg_cnt, rel_cnt, wk_cnt, wk_len, strobe;

  logic n_p_dp, n_p_dm, n_configured, n_scm8, n_ack_en, n_rap, n_cfg_line, n_cfg_ack, n_wk_k, n_strobe_seen;
  logic n_dp_oe, n_dp_d, n_dm_oe, n_dm_d;
  logic [3:0] n_st;
  logic [1:0] n_rx, n_op;
  logic [5:0] n_addr;
  logic [7:0] n_rd;
  logic [63:0] n_bits;
  logic [7:0] n_regs [0:63];
  int n_se1, n_kc, n_idle_cnt, n_turn, n_ackdly, n_cfg_cnt, n_rel_cnt, n_wk_cnt, n_wk_len, n_strobe;
  logic o_cm_rx, o_cm_ok, o_xese, o_rap_done;
  logic [3:0] o_cm;
  logic [7:0] o_rap_data;
  logic rise, fall, ok, par, keep, ro, low;
  logic [7:0] d;
  logic [3:0] cmv;
  int w, c, s, ka;

  always_comb begin
    rise = i_dp && !p_dp;
    fall = !i_dp && p_dp;
    n_p_dp = i_dp; n_p_dm = i_dm;
    n_configured = configured; n_scm8 = scm8; n_ack_en = ack_en; n_rap = rap; n_cfg_line = cfg_line; n_cfg_ack = cfg_ack;
    n_wk_k = wk_k; n_strobe_seen = strobe_seen; n_dp_oe = dp_oe; n_dp_d = dp_d; n_dm_oe = dm_oe; n_dm_d = dm_d;
    n_st = st; n_rx = rx; n_op = op; n_addr = addr; n_rd = rd; n_bits = bits;
    n_se1 = se1; n_kc = kc; n_idle_cnt = idle_cnt; n_turn = turn; n_ackdly = ackdly; n_cfg_cnt = cfg_cnt; n_rel_cnt = rel_cnt;
    n_wk_cnt = wk_cnt; n_wk_len = wk_len; n_strobe = strobe;
    for (ka = 0; ka < 64; ka++) n_regs[ka] = regs[ka];
    o_cm_rx = 1'b0; o_cm_ok = 1'b0; o_xese = 1'b0; o_rap_done = 1'b0; o_cm = 4'd0; o_rap_data = 8'd0;
    ok = 1'b0; par = 1'b0; keep = 1'b0; ro = 1'b0; low = 1'b0; d = 8'd0; cmv = 4'd0; w = 0; c = 0; s = 0;

    // the end of an eSE1
    if (i_dp && i_dm) begin
      n_se1 = se1 + 1;
    end else begin
      if (p_dp && p_dm && se1 > 0) begin
        w = se1;
        if (w >= 21600) begin
          o_xese = 1'b1;
          n_st = ST_DEFAULT; n_configured = 1'b0; n_rx = 2'd0; n_cfg_ack = 1'b0; n_cfg_cnt = 0; n_dp_oe = 1'b0; n_dm_oe = 1'b0;
          for (ka = 4; ka < 64; ka++) begin
            keep = (ka == 7) || (ka == 8) || (ka == 9) || (ka == 10) || (ka == 4 && fault != 4'd8);
            if (!keep) n_regs[ka] = 8'd0;
          end
          if (fault == 4'd8) n_regs[4] = 8'd0;
        end else if (!i_dp && i_dm && (n_st == ST_L1 || n_st == ST_L2 || n_st == ST_WAKE)) begin
          n_st = ST_RESUME; n_dp_oe = 1'b0; n_dm_oe = 1'b0; n_strobe_seen = 1'b0;
        end else if (!i_dp && !i_dm && w < 400) begin
          n_rx = 2'd1; n_scm8 = (w >= 64); n_kc = 0; n_bits = 64'd0; n_rap = 1'b0; n_ack_en = 1'b0; n_idle_cnt = 0;
        end
      end
      n_se1 = 0;
    end

    // configuration
    if (n_st == ST_DEFAULT && n_rx == 2'd0) begin
      if (!n_cfg_ack) begin
        if (i_dp && !i_dm) begin n_cfg_cnt = n_cfg_cnt + 1; n_cfg_line = 1'b0; end
        else if (i_dm && !i_dp) begin n_cfg_cnt = n_cfg_cnt + 1; n_cfg_line = 1'b1; end
        else n_cfg_cnt = 0;
        if (n_cfg_cnt >= 2) begin
          n_cfg_ack = 1'b1; n_rel_cnt = 0;
          if (n_cfg_line) begin n_dp_oe = 1'b1; n_dp_d = 1'b1; end
          else begin n_dm_oe = 1'b1; n_dm_d = 1'b1; end
        end
      end else begin
        low = n_cfg_line ? !i_dm : !i_dp;
        if (low) begin
          n_rel_cnt = n_rel_cnt + 1;
          if (n_rel_cnt >= 4) begin
            n_dp_oe = 1'b0; n_dm_oe = 1'b0; n_cfg_ack = 1'b0; n_cfg_cnt = 0; n_configured = 1'b1; n_st = ST_L0;
          end
        end else n_rel_cnt = 0;
      end
    end

    // control message / RAP receiver
    if (n_rx != 2'd0) begin
      if (n_rx == 2'd1 && rise) n_rx = 2'd2;
      if (n_rx == 2'd2) begin
        if (rise) begin
          c = n_kc; n_kc = n_kc + 1; n_idle_cnt = 0;
          if (c == 7) n_ackdly = (fault == 4'd4) ? 3 : (fault == 4'd3 && n_bits[3:0] == 4'd2) ? -1 : 0;
          if (c == 8) begin
            if (fault == 4'd3 && n_bits[3:0] == 4'd2 && n_ack_en) begin n_dm_oe = 1'b1; n_dm_d = 1'b1; end
            else if (n_ack_en) begin n_dm_oe = 1'b1; n_dm_d = 1'b0; end
            else n_dm_oe = 1'b0;
          end
          if (c == 9) n_dm_oe = 1'b0;
          if (n_rap && n_op == 2'd1) begin
            s = 18 + n_turn;
            if (c == s) begin n_dm_oe = 1'b1; n_dm_d = 1'b1; end
            else if (c > s && c <= s + 8) begin n_dm_oe = 1'b1; n_dm_d = n_rd[c - s - 1]; end
            else if (c == s + 9) begin n_dm_oe = 1'b1; n_dm_d = 1'b0; end
            else if (c == s + 10) n_dm_oe = 1'b0;
          end
        end else if (fall) begin
          c = n_kc - 1;
          if (c < 64) n_bits[c] = i_dm;
          if (c == 4) begin
            cmv = n_bits[3:0];
            par = n_bits[4];
            ok = (($countones(cmv) + (par ? 1 : 0)) % 2) == 1;
            n_ack_en = (fault == 4'd1) ? 1'b1 : (fault == 4'd2) ? (cmv != 4'd2 && ok) : ok;
            n_rap = (cmv == 4'd15) && n_ack_en;
          end
          if (c == 17 && n_rap) begin
            n_op = n_bits[11:10];
            n_addr = n_bits[17:12];
            n_turn = (fault == 4'd5) ? 2 : (fault == 4'd11) ? 65 : 4;
            n_rd = n_regs[n_bits[17:12]] ^ ((fault == 4'd6) ? 8'd1 : 8'd0);
          end
          if (c == 25 && n_rap && n_op != 2'd1) begin
            d = n_bits[25:18];
            ro = (n_addr < 6'd4) && (fault != 4'd7);
            if (!ro) begin
              if (n_op == 2'd0) n_regs[n_addr] = d;
              else if (n_op == 2'd2) n_regs[n_addr] = n_regs[n_addr] & ~d;
              else n_regs[n_addr] = n_regs[n_addr] | d;
            end
            o_rap_done = 1'b1;
            o_rap_data = n_regs[n_addr];
          end
          if (c == 9) begin
            cmv = n_bits[3:0];
            o_cm_rx = 1'b1; o_cm = cmv; o_cm_ok = n_ack_en;
            if (!n_rap && n_ack_en) begin
              if (cmv == 4'd0 && n_configured && !i_native && n_st == ST_L0) n_st = ST_L1;
              else if (cmv == 4'd1 && n_configured && !i_native && (n_st == ST_L0 || n_st == ST_L1)) n_st = ST_L2;
              else if (cmv == 4'd2) n_st = n_configured ? ST_L0 : ST_DEFAULT;
            end
          end
        end else if (!i_dp) begin
          n_idle_cnt = n_idle_cnt + 1;
          if (n_idle_cnt >= 12) n_rx = 2'd0;
        end
      end
      if (n_ackdly == 0) begin
        if (n_ack_en) begin n_dm_oe = 1'b1; n_dm_d = 1'b1; end
        n_ackdly = -1;
      end else if (n_ackdly > 0) n_ackdly = n_ackdly - 1;
    end

    // Remote Wake and Resume
    if ((n_st == ST_L1 || n_st == ST_L2 || n_st == ST_L0) && i_wake && (i_native || n_st != ST_L0)) begin
      n_wk_cnt = 0;
      n_wk_len = i_native ? 0 : (n_st == ST_L2 && fault != 4'd9) ? 160 : 20;
      n_st = ST_WAKE; n_wk_k = 1'b0;
      if (n_wk_len > 0) begin
        n_dp_oe = 1'b1; n_dp_d = 1'b1; n_dm_oe = 1'b1; n_dm_d = 1'b1;
      end else begin
        n_dm_oe = 1'b1; n_dm_d = 1'b1; n_dp_oe = 1'b1; n_dp_d = 1'b0; n_wk_k = 1'b1;
      end
    end else if (n_st == ST_WAKE) begin
      if (i_dp || i_dm) begin
        n_dp_oe = 1'b0; n_dm_oe = 1'b0; n_st = ST_RESUME; n_strobe_seen = 1'b0;
      end else if (!n_wk_k) begin
        n_wk_cnt = n_wk_cnt + 1;
        if (n_wk_cnt >= n_wk_len) begin n_dp_d = 1'b0; n_wk_k = 1'b1; end
      end
    end else if (n_st == ST_RESUME) begin
      if (rise && !i_dm) begin n_strobe_seen = 1'b1; n_strobe = 0; end
      if (n_strobe_seen && i_dp) n_strobe = n_strobe + 1;
      if (n_strobe_seen && fall) begin n_st = ST_L0; n_strobe_seen = 1'b0; end
    end
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      p_dp <= 1'b0; p_dm <= 1'b0; configured <= 1'b0; scm8 <= 1'b0; ack_en <= 1'b0; rap <= 1'b0; cfg_line <= 1'b0; cfg_ack <= 1'b0;
      wk_k <= 1'b0; strobe_seen <= 1'b0; dp_oe <= 1'b0; dp_d <= 1'b0; dm_oe <= 1'b0; dm_d <= 1'b0;
      st <= ST_DEFAULT; rx <= 2'd0; op <= 2'd0; addr <= 6'd0; rd <= 8'd0; bits <= 64'd0;
      se1 <= 0; kc <= 0; idle_cnt <= 0; turn <= 4; ackdly <= -1; cfg_cnt <= 0; rel_cnt <= 0; wk_cnt <= 0; wk_len <= 0; strobe <= 0;
      for (ka = 0; ka < 64; ka++) regs[ka] <= 8'd0;
      regs[0] <= 8'h34; regs[1] <= 8'h12; regs[2] <= 8'h78; regs[3] <= 8'h56; regs[4] <= 8'h22;
      b <= 32'd0;
    end else begin
      p_dp <= n_p_dp; p_dm <= n_p_dm; configured <= n_configured; scm8 <= n_scm8; ack_en <= n_ack_en; rap <= n_rap;
      cfg_line <= n_cfg_line; cfg_ack <= n_cfg_ack; wk_k <= n_wk_k; strobe_seen <= n_strobe_seen;
      dp_oe <= n_dp_oe; dp_d <= n_dp_d; dm_oe <= n_dm_oe; dm_d <= n_dm_d;
      st <= n_st; rx <= n_rx; op <= n_op; addr <= n_addr; rd <= n_rd; bits <= n_bits;
      se1 <= n_se1; kc <= n_kc; idle_cnt <= n_idle_cnt; turn <= n_turn; ackdly <= n_ackdly; cfg_cnt <= n_cfg_cnt;
      rel_cnt <= n_rel_cnt; wk_cnt <= n_wk_cnt; wk_len <= n_wk_len; strobe <= n_strobe;
      for (ka = 0; ka < 64; ka++) regs[ka] <= n_regs[ka];
      b <= {8'd0, o_rap_data, o_rap_done, o_xese, o_cm_ok, o_cm, o_cm_rx, n_st, n_dm_d, n_dm_oe, n_dp_d, n_dp_oe};
    end
  end
endmodule
