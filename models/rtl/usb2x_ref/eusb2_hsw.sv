// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// An eUSB2 native high-speed device port (eUSPn): it enters HS on the EOReset strobe on eD+ (TSTROBE), decodes the packets of the host from the
// differential levels of the HS port pair (symbols of a half-UI tick pair: NRZI, SYNC of 32 UI, the PID byte), answers a micro-SOF with an
// analog ping (a K of 8 UI starting 16 UI after the end of the EOP, then the eSE0 drive of 2 UI) and a DATA0 packet with an ACK handshake packet
// (SYNC, PID D2, EOP of 8 UI, the eSE0 drive). The RTL twin of the Rust `HswDev` (crates/usb/src/eusb2_hsw_bench.rs). One tick = half an HS UI
// (TICK_PS = 1042; the bench computes its time as n * 3125 / 3 ps).
//   a (bench -> RTL): [1:0] host level (0 idle, 1 J, 2 K, 3 eSE0 driven) [2] eD+ (single-ended)
//   b (RTL -> bench): [1:0] the level the device drives (same codes)
// fault: 1 the SYNC of the ACK is 24 UI (EUSB-45), 2 the PID check nibble of the ACK is wrong (EUSB-46), 3 the EOP of the ACK is 7 UI
//        (EUSB-46), 4 the analog ping starts 5.5 UI after the EOP (EUSB-47), 5 the ping lasts 6 UI (EUSB-47), 6 it starts 35 UI after the EOP
//        (EUSB-47), 7 no analog ping (EUSB-48), 8 the eSE0 drive after a packet lasts 6 UI (EUSB-13).
`timescale 1ps/1ps

module eusb2_hsw #(
  parameter int TICK_PS = 1042
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  function automatic logic [63:0] ack_vec(input int sync, input logic [7:0] pid, input int eop);
    logic [63:0] v;
    logic cur;
    int n;
    v = 64'd0;
    n = 0;
    for (int i = 0; i < sync - 2; i++) begin
      v[n] = (i % 2 == 0);
      n++;
    end
    v[n] = 1'b1; n++;
    v[n] = 1'b1; n++;
    cur = 1'b1;
    for (int q = 0; q < 8; q++) begin
      if (!pid[q]) cur = !cur;
      v[n] = cur; n++;
    end
    cur = !cur;
    for (int i = 0; i < eop; i++) begin
      v[n] = cur; n++;
    end
    return v;
  endfunction

  logic hs, p_eplus, prev, n_hs, n_prev, ep;
  logic [1:0] cur, n_cur, lvl, out;
  logic [7:0] pid, n_pid;
  logic [1:0] kind, n_kind;
  logic [63:0] txv, n_txv;
  int strobe_cnt, n_strobe, run, n_run, idx, n_idx, wait_c, n_wait, ping, n_ping, se0, n_se0, tx_len, n_txlen, tx_i, n_tx_i, tx_t, n_tx_t, nn, j;
  logic k;

  always_comb begin
    lvl = a[1:0];
    ep = a[2];
    n_hs = hs; n_strobe = strobe_cnt;
    if (ep) n_strobe = strobe_cnt + 1;
    else begin
      if (p_eplus && strobe_cnt >= 10) n_hs = 1'b1;
      n_strobe = 0;
    end
    n_cur = cur; n_run = run; n_idx = idx; n_pid = pid; n_prev = prev; n_wait = wait_c; n_kind = kind;
    if (lvl != cur) begin
      if (cur == 2'd1 || cur == 2'd2) begin
        if (n_hs) begin
          nn = run / 2;
          for (j = 0; j < 64; j++) begin
            if (j < nn) begin
              k = (cur == 2'd2);
              if (n_idx >= 32 && n_idx < 40) begin
                if (k == n_prev) n_pid[n_idx - 32] = 1'b1;
              end
              n_prev = k;
              n_idx = n_idx + 1;
            end
          end
        end
        if (lvl != 2'd1 && lvl != 2'd2) begin
          if (n_hs && n_idx >= 41) begin
            if (n_pid == 8'hA5) begin
              n_wait = (fault == 4'd4) ? 10 : (fault == 4'd6) ? 70 : 30;
              n_kind = 2'd1;
            end else if (n_pid == 8'hC3) begin
              n_wait = 40;
              n_kind = 2'd2;
            end
          end
          n_idx = 0; n_pid = 8'd0;
        end
      end
      n_cur = lvl; n_run = 1;
    end else n_run = run + 1;
    // ---- the response
    out = 2'd0;
    n_ping = ping; n_se0 = se0; n_tx_i = tx_i; n_tx_t = tx_t; n_txlen = tx_len; n_txv = txv;
    if (n_wait >= 0) begin
      if (n_wait == 0) begin
        n_wait = -1;
        if (n_kind == 2'd1 && fault != 4'd7) n_ping = (fault == 4'd5) ? 12 : 16;
        else if (n_kind == 2'd2) begin
          n_tx_i = 0; n_tx_t = 0;
          case (fault)
            4'd1: begin n_txlen = 24 + 8 + 8; n_txv = ack_vec(24, 8'hD2, 8); end
            4'd2: begin n_txlen = 32 + 8 + 8; n_txv = ack_vec(32, 8'h52, 8); end
            4'd3: begin n_txlen = 32 + 8 + 7; n_txv = ack_vec(32, 8'hD2, 7); end
            default: begin n_txlen = 32 + 8 + 8; n_txv = ack_vec(32, 8'hD2, 8); end
          endcase
        end
      end else n_wait = n_wait - 1;
    end
    if (n_ping > 0) begin
      out = 2'd2;
      n_ping = n_ping - 1;
      if (n_ping == 0) n_se0 = (fault == 4'd8) ? 12 : 4;
    end else if (n_tx_i < n_txlen) begin
      out = n_txv[n_tx_i] ? 2'd2 : 2'd1;
      n_tx_t = n_tx_t + 1;
      if (n_tx_t == 2) begin
        n_tx_t = 0;
        n_tx_i = n_tx_i + 1;
        if (n_tx_i == n_txlen) n_se0 = (fault == 4'd8) ? 12 : 4;
      end
    end else if (n_se0 > 0) begin
      out = 2'd3;
      n_se0 = n_se0 - 1;
    end
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      hs <= 1'b0; p_eplus <= 1'b0; prev <= 1'b1; cur <= 2'd0; pid <= 8'd0; kind <= 2'd0; txv <= 64'd0;
      strobe_cnt <= 0; run <= 0; idx <= 0; wait_c <= -1; ping <= 0; se0 <= 0; tx_len <= 0; tx_i <= 0; tx_t <= 0;
      b <= 32'd0;
    end else begin
      hs <= n_hs; p_eplus <= ep; prev <= n_prev; cur <= n_cur; pid <= n_pid; kind <= n_kind; txv <= n_txv;
      strobe_cnt <= n_strobe; run <= n_run; idx <= n_idx; wait_c <= n_wait; ping <= n_ping; se0 <= n_se0; tx_len <= n_txlen; tx_i <= n_tx_i; tx_t <= n_tx_t;
      b <= {30'd0, out};
    end
  end
endmodule
