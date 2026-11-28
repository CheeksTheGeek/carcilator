// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A small USB 2.0 device controller over UTMI (the link side of UTMI+ Level 0): enough to enumerate (GET_DESCRIPTOR device /
// configuration / device_qualifier, SET_ADDRESS, SET_CONFIGURATION, GET_CONFIGURATION, GET_STATUS, endpoint HALT, STALL for anything
// else) and to run a bulk loopback endpoint (OUT 1 -> 1 KiB FIFO -> IN 1), at full speed or, with HS_CAP, at high speed after the
// chirp handshake (PING answered ACK / NAK, OUT answered ACK, never NYET). 8-bit (60 MHz) or 16-bit (30 MHz) data path.
//
// Sources: USB 2.0 ch. 8, 9 (packets, transactions, toggles, requests), 7.1.7.5 (chirp), UTMI 1.05 / USB3500 (interface). Choices the
// specifications leave open ("defined here"): the response delays (tx_wait), the 1 KiB FIFO, the descriptor contents, the chirp
// timing (start 120 us after the reset is recognised, K for 1.5 ms, give up listening after 2 ms).
//
// fault[3:0] (all about endpoint 1, so that enumeration succeeds; each is caught by one rule of the host-side checkers):
//   1 bulk IN data carries a wrong CRC16            (USB-P9)
//   2 bulk IN data always uses DATA0                (USB-X4)
//   3 no handshake after bulk OUT data              (USB-X1)
//   4 handshake after bulk OUT data has broken PID check bits (USB-P1)
//   5 handshake after bulk OUT data comes late (between the maximum response delay and the timeout) (USB-L8)
//   6 DataIn changes while TXReady is low (the data must be held)      (UTMI-U1)
`timescale 1ps/1ps

module usb_dev_utmi #(
  parameter WIDTH16 = 0,   // 0: 8-bit data path (60 MHz), 1: 16-bit (30 MHz)
  parameter HS_CAP  = 0    // answer the high-speed detection handshake
) (
  input  logic        clk,
  input  logic        rst,
  // UTMI: PHY to link
  input  logic [15:0] rx_data,
  input  logic        rx_valid,
  input  logic        rx_valid_h,
  input  logic        rx_active,
  input  logic        rx_error,
  input  logic        tx_ready,
  input  logic [1:0]  line_state,
  // UTMI: link to PHY
  output logic [1:0]  xcvr_select,
  output logic        term_select,
  output logic        suspend_m,
  output logic [1:0]  op_mode,
  output logic        tx_valid,
  output logic        tx_valid_h,
  output logic [15:0] tx_data,
  input  logic [3:0]  fault
);
  localparam CLKM = WIDTH16 ? 30 : 60;            // MHz
  localparam SE0_MIN     = 3 * CLKM;              // 3 us of SE0 is a reset
  localparam CHIRP_DELAY = 120 * CLKM;            // 120 us from the recognised reset to the chirp
  localparam CHIRP_LEN   = 1500 * CLKM;           // 1.5 ms of chirp K (the minimum is 1.0 ms)
  localparam SEG_MIN     = 2 * CLKM;              // a host chirp K / J must last 2 us to count (TFILT 2.5 us nominal, 40 us sent)
  localparam LISTEN_MAX  = 2000 * CLKM;           // no host chirp within 2 ms: back to full speed
  localparam WAIT_FS     = 12 >> WIDTH16;         // CLKs between the end of a received packet and the response, FS
  localparam WAIT_HS     = 2 >> WIDTH16;          // ... HS
  localparam LATE_FS     = 45 >> WIDTH16;
  localparam LATE_HS     = 35 >> WIDTH16;

  assign suspend_m = 1'b1;

  // ---------------------------------------------------------------------------------------------------------------------------
  // descriptors (USB 2.0 9.6)
  // ---------------------------------------------------------------------------------------------------------------------------
  logic hs;  // running at high speed
  function automatic [7:0] dev_desc(input [4:0] i);
    case (i)
      0: dev_desc = 8'd18;  1: dev_desc = 8'd1;   2: dev_desc = 8'h00; 3: dev_desc = 8'h02;   // bcdUSB 2.00
      4: dev_desc = 8'h00;  5: dev_desc = 8'h00;  6: dev_desc = 8'h00; 7: dev_desc = 8'd64;   // class, bMaxPacketSize0 64
      8: dev_desc = 8'h09;  9: dev_desc = 8'h12;  10: dev_desc = 8'h02; 11: dev_desc = 8'h00; // vid 1209 pid 0002
      12: dev_desc = 8'h00; 13: dev_desc = 8'h01; 14: dev_desc = 8'h00; 15: dev_desc = 8'h00; 16: dev_desc = 8'h00; 17: dev_desc = 8'h01;
      default: dev_desc = 8'h00;
    endcase
  endfunction
  function automatic [7:0] cfg_desc(input [5:0] i, input h);
    case (i)
      0: cfg_desc = 8'd9;  1: cfg_desc = 8'd2;  2: cfg_desc = 8'd32; 3: cfg_desc = 8'd0;  4: cfg_desc = 8'd1; 5: cfg_desc = 8'd1;
      6: cfg_desc = 8'd0;  7: cfg_desc = 8'h80; 8: cfg_desc = 8'd50;
      9: cfg_desc = 8'd9;  10: cfg_desc = 8'd4; 11: cfg_desc = 8'd0; 12: cfg_desc = 8'd0; 13: cfg_desc = 8'd2; 14: cfg_desc = 8'hFF;
      15: cfg_desc = 8'd0; 16: cfg_desc = 8'd0; 17: cfg_desc = 8'd0;
      18: cfg_desc = 8'd7; 19: cfg_desc = 8'd5; 20: cfg_desc = 8'h01; 21: cfg_desc = 8'h02; 22: cfg_desc = h ? 8'h00 : 8'h40; 23: cfg_desc = h ? 8'h02 : 8'h00; 24: cfg_desc = 8'd0;
      25: cfg_desc = 8'd7; 26: cfg_desc = 8'd5; 27: cfg_desc = 8'h81; 28: cfg_desc = 8'h02; 29: cfg_desc = h ? 8'h00 : 8'h40; 30: cfg_desc = h ? 8'h02 : 8'h00; 31: cfg_desc = 8'd0;
      default: cfg_desc = 8'h00;
    endcase
  endfunction
  function automatic [7:0] qual_desc(input [3:0] i);
    case (i)
      0: qual_desc = 8'd10; 1: qual_desc = 8'd6; 2: qual_desc = 8'h00; 3: qual_desc = 8'h02; 7: qual_desc = 8'd64; 8: qual_desc = 8'd1;
      default: qual_desc = 8'h00;
    endcase
  endfunction

  // ---------------------------------------------------------------------------------------------------------------------------
  // CRCs (USB 2.0 8.3.5), reflected forms
  // ---------------------------------------------------------------------------------------------------------------------------
  function automatic [15:0] crc16_byte(input [15:0] c, input [7:0] d);
    reg [15:0] r;
    integer k;
    begin
      r = c ^ {8'h00, d};
      for (k = 0; k < 8; k = k + 1) r = r[0] ? ((r >> 1) ^ 16'hA001) : (r >> 1);
      crc16_byte = r;
    end
  endfunction
  function automatic crc5_ok(input [10:0] field, input [4:0] bits);
    reg [4:0] r;
    reg t;
    integer k;
    begin
      r = 5'h1F;
      for (k = 0; k < 11; k = k + 1) begin
        t = r[4] ^ field[k];
        r = {r[3:0], 1'b0};
        if (t) r = r ^ 5'h05;
      end
      for (k = 0; k < 5; k = k + 1) begin
        t = r[4] ^ bits[k];
        r = {r[3:0], 1'b0};
        if (t) r = r ^ 5'h05;
      end
      crc5_ok = (r == 5'b01100);
    end
  endfunction

  // ---------------------------------------------------------------------------------------------------------------------------
  // device state
  // ---------------------------------------------------------------------------------------------------------------------------
  localparam [3:0] P_OUT = 4'h1, P_IN = 4'h9, P_SOF = 4'h5, P_SETUP = 4'hD, P_DATA0 = 4'h3, P_DATA1 = 4'hB,
                   P_ACK = 4'h2, P_NAK = 4'hA, P_STALL = 4'hE, P_PING = 4'h4;

  logic [6:0]  addr;
  logic [6:0]  addr_next;
  logic        addr_pend;
  logic        configured;
  logic        halt1;
  // toggles
  logic c_out_exp, c_in_tog, b_out_exp, b_in_tog;

  // control transfer state
  logic [1:0]  c_stage;   // 0 idle, 1 data stage (IN), 2 status stage by IN (ZLP), 3 status stage by OUT (ZLP)
  logic        c_stall;
  logic [2:0]  c_sel;     // 1 device, 2 configuration, 3 qualifier, 4 two zero bytes, 5 configuration value, 6 one zero byte
  logic [10:0] c_total, c_sent;
  logic [10:0] c_chunk;
  logic        c_apply_cfg;
  logic [7:0]  c_cfgval;

  // FIFO of the loopback endpoint
  logic [7:0]  mem [0:2047];
  logic [10:0] wr_ptr, rd_ptr;
  logic [11:0] cnt;
  logic [11:0] b_inflight;

  // receive capture
  logic [7:0]  hdr [0:15];
  logic [10:0] rxn;
  logic [15:0] rcrc;
  logic        rx_act_d, rx_bad;
  logic        proc;
  logic        tk_valid;
  logic [3:0]  tk_pid;
  logic [3:0]  tk_ep;
  logic        mem_wr_en;

  // transmit
  localparam [1:0] T_IDLE = 2'd0, T_WAIT = 2'd1, T_SEND = 2'd2;
  logic [1:0]  tstate;
  logic [7:0]  twait;
  logic [3:0]  t_pid;       // PID of the packet
  logic        t_data;      // a data packet (payload + CRC16) or a handshake
  logic [1:0]  t_src;       // 0 control, 1 bulk FIFO
  logic [10:0] t_len;
  logic [10:0] t_idx;
  logic [15:0] t_crc;
  logic        t_badpid;
  logic        t_badcrc;
  logic        await_ack;   // data sent, waiting for the host's ACK
  logic [1:0]  await_src;

  // speed negotiation
  localparam [2:0] S_FS = 3'd0, S_CW = 3'd1, S_CHIRP = 3'd2, S_LISTEN = 3'd3, S_HS = 3'd4, S_RSTEND = 3'd5;
  logic [2:0]  sstate;
  logic [31:0] scnt;
  logic [31:0] se0_cnt;
  logic [1:0]  ls_prev;
  logic [31:0] seg_cnt;
  logic [2:0]  kj;

  // ---------------------------------------------------------------------------------------------------------------------------
  // combinational: payload bytes, the presented TX word
  // ---------------------------------------------------------------------------------------------------------------------------
  function automatic [7:0] payload(input [1:0] src, input [10:0] i);
    reg [10:0] off;
    begin
      if (src == 2'd1) payload = mem[(rd_ptr + i[10:0]) & 11'h7FF];
      else begin
        off = c_sent + i;
        case (c_sel)
          3'd1: payload = dev_desc(off[4:0]);
          3'd2: payload = cfg_desc(off[5:0], hs);
          3'd3: payload = qual_desc(off[3:0]);
          3'd5: payload = {7'd0, configured};
          default: payload = 8'h00;
        endcase
      end
    end
  endfunction

  wire [7:0] pid_byte = t_badpid ? {t_pid, t_pid} : {~t_pid, t_pid};
  wire [10:0] total_bytes = t_data ? (t_len + 11'd3) : 11'd1;

  // byte s(i) of the stream and the CRC after it, for the word at t_idx
  logic [7:0]  b0, b1;
  logic        b1_ok;
  logic [15:0] crc_a, crc_b;
  always_comb begin
    b0 = 8'h00; b1 = 8'h00; b1_ok = 1'b0; crc_a = t_crc; crc_b = t_crc;
    // first byte of the word
    if (t_idx == 0) b0 = pid_byte;
    else if (t_idx <= t_len) begin
      b0 = payload(t_src, t_idx - 11'd1);
      crc_a = crc16_byte(t_crc, b0);
    end else if (t_idx == t_len + 11'd1) b0 = ~t_crc[7:0] ^ (t_badcrc ? 8'h10 : 8'h00);
    else b0 = ~t_crc[15:8];
    crc_b = crc_a;
    // second byte (16-bit mode)
    if (WIDTH16 != 0 && (t_idx + 11'd1) < total_bytes) begin
      b1_ok = 1'b1;
      if ((t_idx + 11'd1) <= t_len) begin
        b1 = payload(t_src, t_idx);
        crc_b = crc16_byte(crc_a, b1);
      end else if ((t_idx + 11'd1) == t_len + 11'd1) b1 = ~crc_a[7:0] ^ (t_badcrc ? 8'h10 : 8'h00);
      else b1 = ~crc_a[15:8];
    end
  end
  wire chirp_now = (sstate == S_CHIRP);
  // fault 6: DataIn changes while TXReady is low (it must be held)
  wire hold_bad = (fault == 4'd6) && tx_valid && !tx_ready;
  assign tx_data    = chirp_now ? 16'h0000 : (hold_bad ? ~{b1, b0} : {b1, b0});
  assign tx_valid_h = tx_valid & b1_ok & ~chirp_now;

  // ---------------------------------------------------------------------------------------------------------------------------
  // the clocked behaviour
  // ---------------------------------------------------------------------------------------------------------------------------
  wire [10:0] mps_b = hs ? 11'd512 : 11'd64;
  wire [11:0] free_b = 12'd2048 - cnt;
  wire [7:0]  rxb0 = hdr[0];
  wire        is_data_pid = (rxb0[3:0] == P_DATA0) || (rxb0[3:0] == P_DATA1);
  // the FIFO takes a packet only when it has room for a maximum-size one plus the two CRC bytes written speculatively (defined here)
  wire        fifo_room = (free_b >= {1'b0, mps_b} + 12'd2);
  wire        pid_ok = (rxb0[3:0] == ~rxb0[7:4]);
  wire [10:0] tfield = {hdr[2][2:0], hdr[1]};
  wire        tok_crc_ok = crc5_ok(tfield, hdr[2][7:3]);
  wire [6:0]  t_addr = tfield[6:0];
  wire [3:0]  t_ep_f = tfield[10:7];
  wire        dcrc_ok = (rcrc == 16'hB001);
  wire [10:0] dlen = rxn - 11'd3;

  task automatic start_tx(input [3:0] pid, input data, input [1:0] src, input [10:0] len, input [7:0] wait_clks, input badpid, input badcrc);
    begin
      t_pid <= pid; t_data <= data; t_src <= src; t_len <= len; t_idx <= 11'd0; t_crc <= 16'hFFFF;
      twait <= wait_clks; tstate <= T_WAIT; t_badpid <= badpid; t_badcrc <= badcrc;
    end
  endtask

  function automatic [7:0] resp_wait(input late);
    resp_wait = hs ? (WAIT_HS + (late ? LATE_HS : 0)) : (WAIT_FS + (late ? LATE_FS : 0));
  endfunction

  logic        was_tx_acc;
  logic [10:0] n_chunk;
  logic [7:0]  r_bm, r_req;
  logic [15:0] r_val, r_idx, r_len;
  logic        r_dirin;
  logic        h_ok;

  always @(posedge clk) begin
    if (rst) begin
      addr <= 7'd0; addr_next <= 7'd0; addr_pend <= 1'b0; configured <= 1'b0; halt1 <= 1'b0;
      c_out_exp <= 1'b1; c_in_tog <= 1'b1; b_out_exp <= 1'b0; b_in_tog <= 1'b0;
      c_stage <= 2'd0; c_stall <= 1'b0; c_sel <= 3'd0; c_total <= 11'd0; c_sent <= 11'd0; c_chunk <= 11'd0;
      wr_ptr <= 11'd0; rd_ptr <= 11'd0; cnt <= 12'd0; b_inflight <= 12'd0;
      rxn <= 11'd0; rcrc <= 16'hFFFF; rx_act_d <= 1'b0; rx_bad <= 1'b0; proc <= 1'b0; tk_valid <= 1'b0; tk_pid <= 4'd0; tk_ep <= 4'd0;
      tstate <= T_IDLE; twait <= 8'd0; tx_valid <= 1'b0; t_pid <= 4'd0; t_data <= 1'b0; t_src <= 2'd0; t_len <= 11'd0; t_idx <= 11'd0;
      t_crc <= 16'hFFFF; t_badpid <= 1'b0; t_badcrc <= 1'b0; await_ack <= 1'b0; await_src <= 2'd0;
      xcvr_select <= 2'd1; term_select <= 1'b1; op_mode <= 2'd0; hs <= 1'b0;
      sstate <= S_FS; scnt <= 32'd0; se0_cnt <= 32'd0; ls_prev <= 2'd1; seg_cnt <= 32'd0; kj <= 3'd0;
      c_apply_cfg <= 1'b0; c_cfgval <= 8'd0;
    end else begin
      // ----------------------------------------------------------------------------------------------------------------------
      // receive capture (UTMI: PID first, CRC bytes included, SYNC / EOP stripped)
      // ----------------------------------------------------------------------------------------------------------------------
      rx_act_d <= rx_active;
      if (rx_active && !rx_act_d) begin
        rxn <= 11'd0; rcrc <= 16'hFFFF; rx_bad <= 1'b0;
      end
      if (rx_active && rx_error) rx_bad <= 1'b1;
      if (rx_active && rx_valid) begin
        // low byte
        if (rxn < 16) hdr[rxn[3:0]] <= rx_data[7:0];
        if (rxn != 0) rcrc <= (WIDTH16 != 0 && rx_valid_h) ? crc16_byte(crc16_byte(rcrc, rx_data[7:0]), rx_data[15:8]) : crc16_byte(rcrc, rx_data[7:0]);
        if (rxn != 0 && tk_valid && tk_pid == P_OUT && tk_ep == 4'd1 && fifo_room) mem[(wr_ptr + rxn[10:0] - 11'd1) & 11'h7FF] <= rx_data[7:0];
        if (WIDTH16 != 0 && rx_valid_h) begin
          if (rxn + 1 < 16) hdr[rxn[3:0] + 4'd1] <= rx_data[15:8];
          if (rxn == 0) rcrc <= crc16_byte(16'hFFFF, rx_data[15:8]);
          if (tk_valid && tk_pid == P_OUT && tk_ep == 4'd1 && fifo_room) mem[(wr_ptr + rxn[10:0]) & 11'h7FF] <= rx_data[15:8];
          rxn <= rxn + 11'd2;
        end else begin
          rxn <= rxn + 11'd1;
        end
      end
      if (rx_act_d && !rx_active) proc <= 1'b1;

      // ----------------------------------------------------------------------------------------------------------------------
      // a packet has been received: decide
      // ----------------------------------------------------------------------------------------------------------------------
      if (proc) begin
        proc <= 1'b0;
        if (sstate != S_FS && sstate != S_HS) begin
          // speed negotiation in progress: no packets
        end else if (!rx_bad && pid_ok) begin
          // ---- tokens
          if ((rxb0[3:0] == P_OUT || rxb0[3:0] == P_IN || rxb0[3:0] == P_SETUP || (rxb0[3:0] == P_PING && hs)) && rxn == 3 && tok_crc_ok) begin
            tk_valid <= (t_addr == addr);
            tk_pid <= rxb0[3:0]; tk_ep <= t_ep_f;
            if (t_addr == addr) begin
              // IN: answer now
              if (rxb0[3:0] == P_IN) begin
                if (t_ep_f == 4'd0) begin
                  if (c_stall) start_tx(P_STALL, 1'b0, 2'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                  else if (c_stage == 2'd1) begin
                    n_chunk = (c_total - c_sent > 11'd64) ? 11'd64 : (c_total - c_sent);
                    c_chunk <= n_chunk;
                    start_tx(c_in_tog ? P_DATA1 : P_DATA0, 1'b1, 2'd0, n_chunk, resp_wait(1'b0), 1'b0, 1'b0);
                    await_ack <= 1'b1; await_src <= 2'd0;
                  end else if (c_stage == 2'd2) begin
                    start_tx(P_DATA1, 1'b1, 2'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                    await_ack <= 1'b1; await_src <= 2'd0;
                  end else start_tx(P_NAK, 1'b0, 2'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                end else if (t_ep_f == 4'd1 && configured) begin
                  if (halt1) start_tx(P_STALL, 1'b0, 2'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                  else if (cnt == 0) start_tx(P_NAK, 1'b0, 2'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                  else begin
                    n_chunk = (cnt > {1'b0, mps_b}) ? mps_b : cnt[10:0];
                    b_inflight <= {1'b0, n_chunk};
                    start_tx((b_in_tog && fault != 4'd2) ? P_DATA1 : P_DATA0, 1'b1, 2'd1, n_chunk, resp_wait(1'b0), 1'b0, fault == 4'd1);
                    await_ack <= 1'b1; await_src <= 2'd1;
                  end
                end
              end else if (rxb0[3:0] == P_PING && t_ep_f == 4'd1 && configured) begin
                if (halt1) start_tx(P_STALL, 1'b0, 2'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                else if (fifo_room) start_tx(P_ACK, 1'b0, 2'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                else start_tx(P_NAK, 1'b0, 2'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
              end
            end
          // ---- data after OUT / SETUP
          end else if (is_data_pid && rxn >= 3 && dcrc_ok && tk_valid && (tk_pid == P_OUT || tk_pid == P_SETUP)) begin
            tk_valid <= 1'b0;
            h_ok = (rxb0[3:0] == P_DATA1);
            if (tk_pid == P_SETUP && tk_ep == 4'd0 && rxb0[3:0] == P_DATA0 && dlen == 11'd8) begin
              // ---- SETUP: parse the request
              r_bm = hdr[1]; r_req = hdr[2]; r_val = {hdr[4], hdr[3]}; r_idx = {hdr[6], hdr[5]}; r_len = {hdr[8], hdr[7]};
              r_dirin = r_bm[7];
              c_out_exp <= 1'b1; c_in_tog <= 1'b1; c_stall <= 1'b0; c_sent <= 11'd0; c_stage <= 2'd0; await_ack <= 1'b0;
              c_apply_cfg <= 1'b0;
              if (r_bm == 8'h80 && r_req == 8'd6) begin
                // GET_DESCRIPTOR
                case (r_val[15:8])
                  8'd1: begin c_sel <= 3'd1; c_total <= (r_len < 18) ? r_len[10:0] : 11'd18; end
                  8'd2: begin c_sel <= 3'd2; c_total <= (r_len < 32) ? r_len[10:0] : 11'd32; end
                  8'd6: begin c_sel <= 3'd3; c_total <= (r_len < 10) ? r_len[10:0] : 11'd10; end
                  default: c_stall <= 1'b1;
                endcase
                if (r_val[15:8] == 8'd6 && HS_CAP == 0) c_stall <= 1'b1;
                if (r_val[15:8] == 8'd1 || r_val[15:8] == 8'd2 || (r_val[15:8] == 8'd6 && HS_CAP != 0)) c_stage <= (r_len == 0) ? 2'd3 : 2'd1;
              end else if (r_bm == 8'h00 && r_req == 8'd5) begin
                addr_next <= r_val[6:0]; addr_pend <= 1'b1; c_stage <= 2'd2;
              end else if (r_bm == 8'h00 && r_req == 8'd9) begin
                c_apply_cfg <= 1'b1; c_cfgval <= r_val[7:0]; c_stage <= 2'd2;
              end else if (r_bm == 8'h80 && r_req == 8'd8) begin
                c_sel <= 3'd5; c_total <= (r_len < 1) ? r_len[10:0] : 11'd1; c_stage <= (r_len == 0) ? 2'd3 : 2'd1;
              end else if ((r_bm == 8'h80 || r_bm == 8'h81 || r_bm == 8'h82) && r_req == 8'd0) begin
                c_sel <= 3'd4; c_total <= (r_len < 2) ? r_len[10:0] : 11'd2; c_stage <= (r_len == 0) ? 2'd3 : 2'd1;
              end else if (r_bm == 8'h02 && (r_req == 8'd1 || r_req == 8'd3) && r_val == 16'd0) begin
                if (r_idx[3:0] == 4'd1) begin
                  halt1 <= (r_req == 8'd3);
                  if (r_req == 8'd1) begin b_out_exp <= 1'b0; b_in_tog <= 1'b0; end
                end
                c_stage <= 2'd2;
              end else if (r_bm == 8'h01 && r_req == 8'd11) begin
                c_stage <= 2'd2;
              end else if (r_bm == 8'h81 && r_req == 8'd10) begin
                c_sel <= 3'd6; c_total <= (r_len < 1) ? r_len[10:0] : 11'd1; c_stage <= (r_len == 0) ? 2'd3 : 2'd1;
              end else begin
                c_stall <= 1'b1;
              end
              start_tx(P_ACK, 1'b0, 2'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
            end else if (tk_pid == P_OUT && tk_ep == 4'd0) begin
              // control OUT: the status stage of a read, or data of a write (none supported)
              if (c_stall) start_tx(P_STALL, 1'b0, 2'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
              else begin
                if (h_ok == c_out_exp && dlen == 0 && (c_stage == 2'd3 || c_stage == 2'd1)) begin
                  c_stage <= 2'd0;
                  c_out_exp <= !c_out_exp;
                end
                start_tx(P_ACK, 1'b0, 2'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
              end
            end else if (tk_pid == P_OUT && tk_ep == 4'd1 && configured) begin
              // ---- bulk OUT
              if (halt1) start_tx(P_STALL, 1'b0, 2'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
              else if (h_ok != b_out_exp) begin
                // a retransmission after a lost ACK: acknowledge, discard (8.6.4)
                if (fault != 4'd3) start_tx(P_ACK, 1'b0, 2'd1, 11'd0, resp_wait(fault == 4'd5), fault == 4'd4, 1'b0);
              end else if (!fifo_room) begin
                start_tx(P_NAK, 1'b0, 2'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
              end else begin
                wr_ptr <= wr_ptr + dlen;
                cnt <= cnt + {1'b0, dlen};
                b_out_exp <= !b_out_exp;
                if (fault != 4'd3) start_tx(P_ACK, 1'b0, 2'd1, 11'd0, resp_wait(fault == 4'd5), fault == 4'd4, 1'b0);
              end
            end
          // ---- host handshake for our data
          end else if (rxb0[3:0] == P_ACK && rxn == 1 && await_ack) begin
            await_ack <= 1'b0;
            if (await_src == 2'd1) begin
              rd_ptr <= rd_ptr + b_inflight[10:0];
              cnt <= cnt - b_inflight;
              b_in_tog <= !b_in_tog;
            end else if (c_stage == 2'd1) begin
              c_sent <= c_sent + c_chunk;
              c_in_tog <= !c_in_tog;
              if (c_chunk < 11'd64 || (c_sent + c_chunk) >= c_total) c_stage <= 2'd3;
            end else if (c_stage == 2'd2) begin
              // the status stage of a no-data request is complete: the request takes effect now
              c_stage <= 2'd0;
              if (addr_pend) begin addr <= addr_next; addr_pend <= 1'b0; end
              if (c_apply_cfg) begin
                configured <= (c_cfgval != 8'd0); c_apply_cfg <= 1'b0;
                b_out_exp <= 1'b0; b_in_tog <= 1'b0; halt1 <= 1'b0;
              end
            end
          end
        end
      end

      // ----------------------------------------------------------------------------------------------------------------------
      // transmit
      // ----------------------------------------------------------------------------------------------------------------------
      case (tstate)
        T_IDLE: ;
        T_WAIT: begin
          // never start while the PHY is receiving
          if (twait != 0) twait <= twait - 8'd1;
          else if (!rx_active) begin
            tx_valid <= 1'b1; tstate <= T_SEND;
          end
        end
        T_SEND: begin
          if (tx_valid && tx_ready) begin
            t_crc <= (WIDTH16 != 0 && b1_ok) ? crc_b : crc_a;
            t_idx <= t_idx + (WIDTH16 != 0 ? 11'd2 : 11'd1);
            if ((t_idx + (WIDTH16 != 0 ? 11'd2 : 11'd1)) >= total_bytes) begin
              tx_valid <= 1'b0; tstate <= T_IDLE;
            end
          end
        end
        default: tstate <= T_IDLE;
      endcase
      // ----------------------------------------------------------------------------------------------------------------------
      // bus reset recognition and the high-speed detection handshake (USB 2.0 7.1.7.5, UTMI+ speed negotiation)
      // ----------------------------------------------------------------------------------------------------------------------
      ls_prev <= line_state;
      if (line_state == ls_prev) seg_cnt <= seg_cnt + 1; else seg_cnt <= 32'd1;
      if (line_state == 2'd0 && !rx_active) se0_cnt <= se0_cnt + 1; else se0_cnt <= 32'd0;
      case (sstate)
        S_FS: begin
          if (se0_cnt >= SE0_MIN) begin
            // reset: default state, address 0, unconfigured
            addr <= 7'd0; addr_pend <= 1'b0; configured <= 1'b0; halt1 <= 1'b0; hs <= 1'b0;
            c_out_exp <= 1'b1; c_in_tog <= 1'b1; b_out_exp <= 1'b0; b_in_tog <= 1'b0; c_stage <= 2'd0; c_stall <= 1'b0;
            wr_ptr <= 11'd0; rd_ptr <= 11'd0; cnt <= 12'd0; await_ack <= 1'b0; tk_valid <= 1'b0; tstate <= T_IDLE; tx_valid <= 1'b0;
            scnt <= 32'd0;
            sstate <= (HS_CAP != 0) ? S_CW : S_RSTEND;
          end
        end
        S_CW: begin
          scnt <= scnt + 1;
          if (scnt >= CHIRP_DELAY) begin
            xcvr_select <= 2'd0; term_select <= 1'b1; op_mode <= 2'd2;
            sstate <= S_CHIRP; scnt <= 32'd0;
          end
        end
        S_CHIRP: begin
          scnt <= scnt + 1;
          // the PHY needs the chirp K from TXValid with data 0 (OpMode 10); one cycle after the mode change
          if (scnt >= 1 && scnt < CHIRP_LEN) begin
            tx_valid <= 1'b1;
          end
          if (scnt >= CHIRP_LEN) begin
            tx_valid <= 1'b0; sstate <= S_LISTEN; scnt <= 32'd0; kj <= 3'd0;
          end
        end
        S_LISTEN: begin
          scnt <= scnt + 1;
          // a host chirp K or J that lasted SEG_MIN CLKs counts when the line state leaves it
          if (line_state != ls_prev && seg_cnt >= SEG_MIN && (ls_prev == 2'd2 || ls_prev == 2'd1)) begin
            if (ls_prev == 2'd2 && (kj == 3'd0 || kj == 3'd2 || kj == 3'd4)) kj <= kj + 3'd1;
            else if (ls_prev == 2'd1 && (kj == 3'd1 || kj == 3'd3 || kj == 3'd5)) kj <= kj + 3'd1;
            else kj <= (ls_prev == 2'd2) ? 3'd1 : 3'd0;
          end
          if (kj == 3'd6) begin
            term_select <= 1'b0; op_mode <= 2'd0; hs <= 1'b1; sstate <= S_HS;
            c_out_exp <= 1'b1; c_in_tog <= 1'b1; b_out_exp <= 1'b0; b_in_tog <= 1'b0;
          end else if (scnt >= LISTEN_MAX) begin
            xcvr_select <= 2'd1; term_select <= 1'b1; op_mode <= 2'd0; sstate <= S_RSTEND;
          end
        end
        S_RSTEND: begin
          if (line_state != 2'd0) begin sstate <= S_FS; se0_cnt <= 32'd0; end
        end
        S_HS: ;
        default: sstate <= S_FS;
      endcase
    end
  end
endmodule
