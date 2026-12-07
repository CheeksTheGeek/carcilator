// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// A small USB 2.0 device controller over UTMI (the link side of UTMI+ Level 0). Control endpoint 0 (GET_DESCRIPTOR device /
// configuration / device_qualifier, SET_ADDRESS, SET/GET_CONFIGURATION, SET/GET_INTERFACE, GET_STATUS device / endpoint, SET / CLEAR
// FEATURE ENDPOINT_HALT and DEVICE_REMOTE_WAKEUP, a vendor write / read pair with an OUT / IN data stage, STALL for anything else) and
// four more endpoints in the configuration:
//   bulk OUT 1 -> 2 KiB FIFO -> bulk IN 1   NAK when the FIFO is full / empty; at high speed PING (ACK / NAK) and NYET
//   interrupt IN 2                          an 8-byte counter report (data toggle, advances on ACK)
//   isochronous OUT 3 / IN 3                a loopback of the last OUT packet; only in alternate setting 1 of the interface (5.6.3)
// 8-bit (60 MHz) or 16-bit (30 MHz) data path, full speed or (HS_CAP) high speed after the chirp handshake. Suspend: after 3.1 ms of
// bus idle (a high-speed device first reverts to full speed and samples the line, 7.1.7.6) the link lowers SuspendM; K on the line
// (host resume) or SE0 (reset) ends it; a device that was armed (vendor request 0x13) with the remote-wakeup feature enabled drives
// resume K after 6 ms of idle (TWTRSM) for 3 ms; after the resume a high-speed device returns to high speed (7.1.7.7). A bus reset
// seen from the high-speed state is noticed after the same 3.1 ms of idle, then the chirp handshake runs again.
//
// Sources: USB 2.0 ch. 8, 9 (packets, transactions, toggles, requests), 7.1.7.5 - 7.1.7.7 (chirp, suspend, resume), UTMI 1.05 /
// USB3500 (interface). Choices the specifications leave open ("defined here"): the response delays (tx_wait), the 2 KiB FIFO, the
// descriptor contents, the chirp timing (start 120 us after the reset is recognised, K for 1.5 ms, give up listening after 2 ms), the
// suspend / wake timings above.
//
// fault[3:0] (all about endpoint 1 or the wake-up, so that enumeration succeeds; each is caught by one rule of the host-side checkers):
//   1 bulk IN data carries a wrong CRC16            (USB-P9)
//   2 bulk IN data always uses DATA0                (USB-X4)
//   3 no handshake after bulk OUT data              (USB-X1)
//   4 handshake after bulk OUT data has broken PID check bits (USB-P1)
//   5 handshake after bulk OUT data comes late (between the maximum response delay and the timeout) (USB-L8)
//   6 DataIn changes while TXReady is low (the data must be held)      (UTMI-U1)
//   7 the remote-wakeup K lasts 0.5 ms instead of 3 ms                   (USB-L18)
//   8 the remote-wakeup K starts after 4 ms of idle instead of 6 ms      (USB-L19)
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
  localparam SUSP_IDLE   = 3100 * CLKM;           // 3.1 ms of idle: HS revert to FS (TWTREV 3.0 - 3.125 ms) / FS suspend
  localparam SAMPLE_WAIT = 100 * CLKM;            // after the revert the line is sampled 100 us later (TWTRSTHS 100 - 875 us)
  localparam WAKE_IDLE   = 6000 * CLKM;           // remote wakeup only after 6 ms of idle (the minimum is 5 ms, TWTRSM)
  localparam WAKE_IDLE_F = 4000 * CLKM;           // fault 8
  localparam WAKE_LEN    = 3000 * CLKM;           // the device drives resume K for 3 ms (1 - 15 ms, TDRSMUP)
  localparam WAKE_LEN_F  = 500 * CLKM;            // fault 7
  localparam WAIT_FS     = 12 >> WIDTH16;         // CLKs between the end of a received packet and the response, FS
  localparam WAIT_HS     = 2 >> WIDTH16;          // ... HS
  localparam LATE_FS     = 45 >> WIDTH16;
  localparam LATE_HS     = 35 >> WIDTH16;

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
  // endpoint descriptor of endpoint `which` (0 bulk OUT 1, 1 bulk IN 1, 2 interrupt IN 2, 3 iso OUT 3, 4 iso IN 3), byte k
  function automatic [7:0] ep_desc(input [2:0] which, input [2:0] k, input h);
    reg [7:0] addr, attr, itv;
    reg [15:0] mps;
    begin
      case (which)
        3'd0: begin addr = 8'h01; attr = 8'h02; mps = h ? 16'd512 : 16'd64; itv = 8'd0; end
        3'd1: begin addr = 8'h81; attr = 8'h02; mps = h ? 16'd512 : 16'd64; itv = 8'd0; end
        3'd2: begin addr = 8'h82; attr = 8'h03; mps = 16'd8;                itv = 8'd4; end
        3'd3: begin addr = 8'h03; attr = 8'h01; mps = 16'd64;               itv = 8'd1; end
        default: begin addr = 8'h83; attr = 8'h01; mps = 16'd64;            itv = 8'd1; end
      endcase
      case (k)
        0: ep_desc = 8'd7;  1: ep_desc = 8'd5;  2: ep_desc = addr; 3: ep_desc = attr;
        4: ep_desc = mps[7:0]; 5: ep_desc = mps[15:8]; default: ep_desc = itv;
      endcase
    end
  endfunction
  // configuration 9 + interface (alt 0: bulk 1 OUT / IN, interrupt 2) 9 + 3 x 7 + interface (alt 1: the same + isochronous 3 OUT / IN)
  // 9 + 5 x 7 = 83 bytes
  function automatic [7:0] cfg_desc(input [6:0] i, input h);
    reg [6:0] j;
    begin
      if (i < 9) begin
        case (i)
          0: cfg_desc = 8'd9;  1: cfg_desc = 8'd2;  2: cfg_desc = 8'd83; 3: cfg_desc = 8'd0;  4: cfg_desc = 8'd1; 5: cfg_desc = 8'd1;
          6: cfg_desc = 8'd0;  7: cfg_desc = 8'hA0; 8: cfg_desc = 8'd50;  // bmAttributes: D7 set, D5 remote wakeup
          default: cfg_desc = 8'h00;
        endcase
      end else if (i < 18) begin
        j = i - 7'd9;   // interface 0, alternate setting 0, three endpoints
        case (j)
          0: cfg_desc = 8'd9;  1: cfg_desc = 8'd4;  2: cfg_desc = 8'd0; 3: cfg_desc = 8'd0; 4: cfg_desc = 8'd3; 5: cfg_desc = 8'hFF;
          default: cfg_desc = 8'd0;
        endcase
      end else if (i < 39) begin
        j = i - 7'd18;
        cfg_desc = ep_desc((j / 7), (j % 7), h);
      end else if (i < 48) begin
        j = i - 7'd39;  // interface 0, alternate setting 1, five endpoints
        case (j)
          0: cfg_desc = 8'd9;  1: cfg_desc = 8'd4;  2: cfg_desc = 8'd0; 3: cfg_desc = 8'd1; 4: cfg_desc = 8'd5; 5: cfg_desc = 8'hFF;
          default: cfg_desc = 8'd0;
        endcase
      end else begin
        j = i - 7'd48;
        cfg_desc = ep_desc((j / 7), (j % 7), h);
      end
    end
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
                   P_ACK = 4'h2, P_NAK = 4'hA, P_STALL = 4'hE, P_PING = 4'h4, P_NYET = 4'h6;

  logic [6:0]  addr;
  logic [6:0]  addr_next;
  logic        addr_pend;
  logic        configured;
  logic        alt;                      // alternate setting of the interface (1: isochronous endpoints present)
  logic        halt_o1, halt_i1;         // endpoint halt of bulk OUT 1 / bulk IN 1
  logic        rwake_en, wake_arm;       // DEVICE_REMOTE_WAKEUP feature, vendor request 0x13
  // toggles
  logic c_out_exp, c_in_tog, b_out_exp, b_in_tog, int_tog;
  logic [7:0] int_seq;

  // control transfer state
  logic [2:0]  c_stage;   // 0 idle, 1 data stage (IN), 2 status stage by IN (ZLP), 3 status stage by OUT (ZLP), 4 data stage (OUT)
  logic        c_stall;
  logic [3:0]  c_sel;     // 1 device, 2 configuration, 3 qualifier, 4 two zero bytes, 5 configuration value, 6 alternate setting,
                          // 7 vendor register file, 8 endpoint status, 9 device status
  logic [10:0] c_total, c_sent;
  logic [10:0] c_chunk;
  logic        c_apply_cfg;
  logic [7:0]  c_cfgval;
  logic [7:0]  c_ep_idx;
  logic [10:0] c_wlen, c_wr;              // control OUT data stage: wLength, bytes accepted
  logic [7:0]  creg [0:255];              // the vendor register file
  logic [8:0]  creg_len;

  // FIFO of the loopback endpoint
  logic [7:0]  mem [0:2047];
  logic [10:0] wr_ptr, rd_ptr;
  logic [11:0] cnt;
  logic [11:0] b_inflight;
  logic [3:0]  zlp_pend;    // zero-length packets received on bulk OUT 1 that the IN side has not echoed yet (5.8.3)

  // isochronous loopback buffer
  logic [7:0]  isobuf [0:63];
  logic [6:0]  iso_len;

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
  logic [2:0]  t_src;       // 0 control, 1 bulk FIFO, 2 isochronous buffer, 3 interrupt report
  logic [10:0] t_len;
  logic [10:0] t_idx;
  logic [15:0] t_crc;
  logic        t_badpid;
  logic        t_badcrc;
  logic        await_ack;   // data sent, waiting for the host's ACK
  logic [2:0]  await_src;

  // speed negotiation, suspend and resume
  localparam [3:0] S_FS = 4'd0, S_CW = 4'd1, S_CHIRP = 4'd2, S_LISTEN = 4'd3, S_HS = 4'd4, S_RSTEND = 4'd5, S_SUSP = 4'd6,
                   S_WAKE = 4'd7, S_RSM = 4'd8;
  logic [3:0]  sstate;
  logic [31:0] scnt;
  logic [31:0] se0_cnt;
  logic [31:0] idle_cnt;
  logic [3:0]  settle;      // CLKs after the revert to full speed during which the line state is still the high-speed idle
  logic [1:0]  ls_prev;
  logic [31:0] seg_cnt;
  logic [2:0]  kj;

  // ---------------------------------------------------------------------------------------------------------------------------
  // combinational: payload bytes, the presented TX word
  // ---------------------------------------------------------------------------------------------------------------------------
  function automatic [7:0] payload(input [2:0] src, input [10:0] i);
    reg [10:0] off;
    begin
      if (src == 3'd1) payload = mem[(rd_ptr + i[10:0]) & 11'h7FF];
      else if (src == 3'd2) payload = isobuf[i[5:0]];
      else if (src == 3'd3) payload = int_seq + i[7:0];
      else begin
        off = c_sent + i;
        case (c_sel)
          4'd1: payload = dev_desc(off[4:0]);
          4'd2: payload = cfg_desc(off[6:0], hs);
          4'd3: payload = qual_desc(off[3:0]);
          4'd5: payload = {7'd0, configured};
          4'd6: payload = {7'd0, alt};
          4'd7: payload = creg[off[7:0]];
          4'd8: payload = (off == 0) ? {7'd0, (c_ep_idx[3:0] == 4'd1) ? (c_ep_idx[7] ? halt_i1 : halt_o1) : 1'b0} : 8'h00;
          4'd9: payload = (off == 0) ? {6'd0, rwake_en, 1'b0} : 8'h00;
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
  wire chirp_now = (sstate == S_CHIRP) || (sstate == S_WAKE);   // K from TXValid with data 0 (OpMode 10)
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

  task automatic start_tx(input [3:0] pid, input data, input [2:0] src, input [10:0] len, input [7:0] wait_clks, input badpid, input badcrc);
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
  logic        nyet_now;
  logic [11:0] free_after;
  logic        idle_now;

  always @(posedge clk) begin
    if (rst) begin
      addr <= 7'd0; addr_next <= 7'd0; addr_pend <= 1'b0; configured <= 1'b0; alt <= 1'b0; halt_o1 <= 1'b0; halt_i1 <= 1'b0;
      rwake_en <= 1'b0; wake_arm <= 1'b0;
      c_out_exp <= 1'b1; c_in_tog <= 1'b1; b_out_exp <= 1'b0; b_in_tog <= 1'b0; int_tog <= 1'b0; int_seq <= 8'd0;
      c_stage <= 3'd0; c_stall <= 1'b0; c_sel <= 4'd0; c_total <= 11'd0; c_sent <= 11'd0; c_chunk <= 11'd0;
      c_ep_idx <= 8'd0; c_wlen <= 11'd0; c_wr <= 11'd0; creg_len <= 9'd0; iso_len <= 7'd0;
      wr_ptr <= 11'd0; rd_ptr <= 11'd0; cnt <= 12'd0; b_inflight <= 12'd0; zlp_pend <= 4'd0;
      rxn <= 11'd0; rcrc <= 16'hFFFF; rx_act_d <= 1'b0; rx_bad <= 1'b0; proc <= 1'b0; tk_valid <= 1'b0; tk_pid <= 4'd0; tk_ep <= 4'd0;
      tstate <= T_IDLE; twait <= 8'd0; tx_valid <= 1'b0; t_pid <= 4'd0; t_data <= 1'b0; t_src <= 3'd0; t_len <= 11'd0; t_idx <= 11'd0;
      t_crc <= 16'hFFFF; t_badpid <= 1'b0; t_badcrc <= 1'b0; await_ack <= 1'b0; await_src <= 3'd0;
      xcvr_select <= 2'd1; term_select <= 1'b1; op_mode <= 2'd0; hs <= 1'b0; suspend_m <= 1'b1;
      sstate <= S_FS; scnt <= 32'd0; se0_cnt <= 32'd0; idle_cnt <= 32'd0; settle <= 4'd0; ls_prev <= 2'd1; seg_cnt <= 32'd0; kj <= 3'd0;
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
        if (rxn != 0 && tk_valid && tk_pid == P_OUT && tk_ep == 4'd0 && c_stage == 3'd4) creg[(c_wr + rxn[10:0] - 11'd1) & 11'h0FF] <= rx_data[7:0];
        if (rxn != 0 && rxn <= 64 && tk_valid && tk_pid == P_OUT && tk_ep == 4'd3) isobuf[rxn[5:0] - 6'd1] <= rx_data[7:0];
        if (WIDTH16 != 0 && rx_valid_h) begin
          if (rxn + 1 < 16) hdr[rxn[3:0] + 4'd1] <= rx_data[15:8];
          if (rxn == 0) rcrc <= crc16_byte(16'hFFFF, rx_data[15:8]);
          if (tk_valid && tk_pid == P_OUT && tk_ep == 4'd1 && fifo_room) mem[(wr_ptr + rxn[10:0]) & 11'h7FF] <= rx_data[15:8];
          if (tk_valid && tk_pid == P_OUT && tk_ep == 4'd0 && c_stage == 3'd4) creg[(c_wr + rxn[10:0]) & 11'h0FF] <= rx_data[15:8];
          if (rxn < 64 && tk_valid && tk_pid == P_OUT && tk_ep == 4'd3) isobuf[rxn[5:0]] <= rx_data[15:8];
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
          // speed negotiation, suspend or resume in progress: no packets
        end else if (!rx_bad && pid_ok) begin
          // ---- tokens
          if ((rxb0[3:0] == P_OUT || rxb0[3:0] == P_IN || rxb0[3:0] == P_SETUP || (rxb0[3:0] == P_PING && hs)) && rxn == 3 && tok_crc_ok) begin
            tk_valid <= (t_addr == addr);
            tk_pid <= rxb0[3:0]; tk_ep <= t_ep_f;
            if (t_addr == addr) begin
              // IN: answer now
              if (rxb0[3:0] == P_IN) begin
                if (t_ep_f == 4'd0) begin
                  if (c_stall) start_tx(P_STALL, 1'b0, 3'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                  else if (c_stage == 3'd1) begin
                    n_chunk = (c_total - c_sent > 11'd64) ? 11'd64 : (c_total - c_sent);
                    c_chunk <= n_chunk;
                    start_tx(c_in_tog ? P_DATA1 : P_DATA0, 1'b1, 3'd0, n_chunk, resp_wait(1'b0), 1'b0, 1'b0);
                    await_ack <= 1'b1; await_src <= 3'd0;
                  end else if (c_stage == 3'd2) begin
                    start_tx(P_DATA1, 1'b1, 3'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                    await_ack <= 1'b1; await_src <= 3'd0;
                  end else start_tx(P_NAK, 1'b0, 3'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                end else if (t_ep_f == 4'd1 && configured) begin
                  if (halt_i1) start_tx(P_STALL, 1'b0, 3'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                  else if (cnt == 0 && zlp_pend != 4'd0) begin
                    // the message ended with a zero-length packet: so does its echo
                    start_tx(b_in_tog ? P_DATA1 : P_DATA0, 1'b1, 3'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                    await_ack <= 1'b1; await_src <= 3'd4;
                  end else if (cnt == 0) start_tx(P_NAK, 1'b0, 3'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                  else begin
                    n_chunk = (cnt > {1'b0, mps_b}) ? mps_b : cnt[10:0];
                    b_inflight <= {1'b0, n_chunk};
                    start_tx((b_in_tog && fault != 4'd2) ? P_DATA1 : P_DATA0, 1'b1, 3'd1, n_chunk, resp_wait(1'b0), 1'b0, fault == 4'd1);
                    await_ack <= 1'b1; await_src <= 3'd1;
                  end
                end else if (t_ep_f == 4'd2 && configured) begin
                  // interrupt IN: always an 8-byte report; the counter advances when the host acknowledged it
                  start_tx(int_tog ? P_DATA1 : P_DATA0, 1'b1, 3'd3, 11'd8, resp_wait(1'b0), 1'b0, 1'b0);
                  await_ack <= 1'b1; await_src <= 3'd3;
                end else if (t_ep_f == 4'd3 && configured && alt) begin
                  // isochronous IN: the last OUT packet, DATA0, no handshake, no toggle
                  start_tx(P_DATA0, 1'b1, 3'd2, {4'd0, iso_len}, resp_wait(1'b0), 1'b0, 1'b0);
                end
              end else if (rxb0[3:0] == P_PING && t_ep_f == 4'd1 && configured) begin
                if (halt_o1) start_tx(P_STALL, 1'b0, 3'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                else if (fifo_room) start_tx(P_ACK, 1'b0, 3'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
                else start_tx(P_NAK, 1'b0, 3'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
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
              c_out_exp <= 1'b1; c_in_tog <= 1'b1; c_stall <= 1'b0; c_sent <= 11'd0; c_stage <= 3'd0; await_ack <= 1'b0;
              c_apply_cfg <= 1'b0; c_ep_idx <= r_idx[7:0];
              if (r_bm == 8'h80 && r_req == 8'd6) begin
                // GET_DESCRIPTOR
                case (r_val[15:8])
                  8'd1: begin c_sel <= 4'd1; c_total <= (r_len < 18) ? r_len[10:0] : 11'd18; end
                  8'd2: begin c_sel <= 4'd2; c_total <= (r_len < 83) ? r_len[10:0] : 11'd83; end
                  8'd6: begin c_sel <= 4'd3; c_total <= (r_len < 10) ? r_len[10:0] : 11'd10; end
                  default: c_stall <= 1'b1;
                endcase
                if (r_val[15:8] == 8'd6 && HS_CAP == 0) c_stall <= 1'b1;
                if (r_val[15:8] == 8'd1 || r_val[15:8] == 8'd2 || (r_val[15:8] == 8'd6 && HS_CAP != 0)) c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h00 && r_req == 8'd5) begin
                addr_next <= r_val[6:0]; addr_pend <= 1'b1; c_stage <= 3'd2;
              end else if (r_bm == 8'h00 && r_req == 8'd9) begin
                c_apply_cfg <= 1'b1; c_cfgval <= r_val[7:0]; c_stage <= 3'd2;
              end else if (r_bm == 8'h80 && r_req == 8'd8) begin
                c_sel <= 4'd5; c_total <= (r_len < 1) ? r_len[10:0] : 11'd1; c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h80 && r_req == 8'd0) begin
                c_sel <= 4'd9; c_total <= (r_len < 2) ? r_len[10:0] : 11'd2; c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h81 && r_req == 8'd0) begin
                c_sel <= 4'd4; c_total <= (r_len < 2) ? r_len[10:0] : 11'd2; c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h82 && r_req == 8'd0) begin
                // GET_STATUS of an endpoint that does not exist (9.4.5): request error
                if (r_idx[3:0] > 4'd3) c_stall <= 1'b1;
                c_sel <= 4'd8; c_total <= (r_len < 2) ? r_len[10:0] : 11'd2; c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h02 && (r_req == 8'd1 || r_req == 8'd3) && r_val == 16'd0) begin
                // ENDPOINT_HALT: set, or clear with the data toggle of that endpoint reset to DATA0 (9.4.1, 5.8.5)
                if (r_idx[3:0] == 4'd1) begin
                  if (r_idx[7]) begin halt_i1 <= (r_req == 8'd3); if (r_req == 8'd1) b_in_tog <= 1'b0; end
                  else begin halt_o1 <= (r_req == 8'd3); if (r_req == 8'd1) b_out_exp <= 1'b0; end
                end else c_stall <= 1'b1;
                c_stage <= 3'd2;
              end else if (r_bm == 8'h00 && (r_req == 8'd1 || r_req == 8'd3) && r_val == 16'd1) begin
                rwake_en <= (r_req == 8'd3); c_stage <= 3'd2;
              end else if (r_bm == 8'h01 && r_req == 8'd11) begin
                // SET_INTERFACE: interface 0, alternate setting 0 or 1; the toggles of the interface's endpoints are initialised
                // (9.1.1.5) and the Halt feature is reset (9.4.5)
                if (r_val > 16'd1 || r_idx != 16'd0) c_stall <= 1'b1;
                else begin alt <= r_val[0]; b_out_exp <= 1'b0; b_in_tog <= 1'b0; int_tog <= 1'b0; halt_o1 <= 1'b0; halt_i1 <= 1'b0; end
                c_stage <= 3'd2;
              end else if (r_bm == 8'h81 && r_req == 8'd10) begin
                c_sel <= 4'd6; c_total <= (r_len < 1) ? r_len[10:0] : 11'd1; c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h40 && r_req == 8'h10) begin
                // vendor write: OUT data stage into the register file (at most 256 bytes)
                c_wlen <= r_len[10:0]; c_wr <= 11'd0;
                if (r_len > 16'd256) c_stall <= 1'b1;
                c_stage <= (r_len == 0) ? 3'd2 : 3'd4;
                if (r_len == 0) creg_len <= 9'd0;
              end else if (r_bm == 8'hC0 && r_req == 8'h11) begin
                // vendor read: IN data stage out of the register file
                c_sel <= 4'd7; c_total <= (r_len < {7'd0, creg_len}) ? r_len[10:0] : {2'd0, creg_len};
                c_stage <= (r_len == 0) ? 3'd3 : 3'd1;
              end else if (r_bm == 8'h40 && r_req == 8'h13) begin
                wake_arm <= r_val[0]; c_stage <= 3'd2;
              end else begin
                c_stall <= 1'b1;
              end
              start_tx(P_ACK, 1'b0, 3'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
            end else if (tk_pid == P_OUT && tk_ep == 4'd0) begin
              // control OUT: a data stage packet of a write, or the status stage of a read
              if (c_stall) start_tx(P_STALL, 1'b0, 3'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
              else begin
                if (c_stage == 3'd4) begin
                  if (h_ok == c_out_exp) begin
                    c_wr <= c_wr + dlen;
                    c_out_exp <= !c_out_exp;
                    if (dlen < 11'd64 || (c_wr + dlen) >= c_wlen) begin
                      creg_len <= (c_wr + dlen > 11'd256) ? 9'd256 : (c_wr + dlen);
                      c_stage <= 3'd2;
                    end
                  end
                end else if (h_ok == c_out_exp && dlen == 0 && (c_stage == 3'd3 || c_stage == 3'd1)) begin
                  c_stage <= 3'd0;
                  c_out_exp <= !c_out_exp;
                end
                start_tx(P_ACK, 1'b0, 3'd0, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
              end
            end else if (tk_pid == P_OUT && tk_ep == 4'd1 && configured) begin
              // ---- bulk OUT
              if (halt_o1) start_tx(P_STALL, 1'b0, 3'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
              else if (h_ok != b_out_exp) begin
                // a retransmission after a lost ACK: acknowledge, discard (8.6.4)
                if (fault != 4'd3) start_tx(P_ACK, 1'b0, 3'd1, 11'd0, resp_wait(fault == 4'd5), fault == 4'd4, 1'b0);
              end else if (!fifo_room) begin
                start_tx(P_NAK, 1'b0, 3'd1, 11'd0, resp_wait(1'b0), 1'b0, 1'b0);
              end else begin
                wr_ptr <= wr_ptr + dlen;
                cnt <= cnt + {1'b0, dlen};
                if (dlen == 11'd0 && zlp_pend != 4'd15) zlp_pend <= zlp_pend + 4'd1;
                b_out_exp <= !b_out_exp;
                // NYET (8.5.1): accepted, but no room for another maximum-size packet (high speed only)
                free_after = 12'd2048 - (cnt + {1'b0, dlen});
                nyet_now = hs && (free_after < {1'b0, mps_b} + 12'd2);
                if (fault != 4'd3) start_tx(nyet_now ? P_NYET : P_ACK, 1'b0, 3'd1, 11'd0, resp_wait(fault == 4'd5), fault == 4'd4, 1'b0);
              end
            end else if (tk_pid == P_OUT && tk_ep == 4'd3 && configured && alt) begin
              // ---- isochronous OUT: no handshake, no retry (8.5.5); the bytes were captured while the packet came in
              iso_len <= (dlen > 11'd64) ? 7'd64 : dlen[6:0];
            end
          // ---- host handshake for our data
          end else if (rxb0[3:0] == P_ACK && rxn == 1 && await_ack) begin
            await_ack <= 1'b0;
            if (await_src == 3'd4) begin
              b_in_tog <= !b_in_tog;
              if (zlp_pend != 4'd0) zlp_pend <= zlp_pend - 4'd1;
            end else if (await_src == 3'd1) begin
              rd_ptr <= rd_ptr + b_inflight[10:0];
              cnt <= cnt - b_inflight;
              b_in_tog <= !b_in_tog;
            end else if (await_src == 3'd3) begin
              int_tog <= !int_tog;
              int_seq <= int_seq + 8'd1;
            end else if (c_stage == 3'd1) begin
              c_sent <= c_sent + c_chunk;
              c_in_tog <= !c_in_tog;
              if (c_chunk < 11'd64 || (c_sent + c_chunk) >= c_total) c_stage <= 3'd3;
            end else if (c_stage == 3'd2) begin
              // the status stage of a no-data request is complete: the request takes effect now
              c_stage <= 3'd0;
              if (addr_pend) begin addr <= addr_next; addr_pend <= 1'b0; end
              if (c_apply_cfg) begin
                configured <= (c_cfgval != 8'd0); c_apply_cfg <= 1'b0;
                b_out_exp <= 1'b0; b_in_tog <= 1'b0; int_tog <= 1'b0; halt_o1 <= 1'b0; halt_i1 <= 1'b0; alt <= 1'b0;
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
      // bus reset recognition, the high-speed detection handshake (USB 2.0 7.1.7.5), suspend and resume (7.1.7.6, 7.1.7.7)
      // ----------------------------------------------------------------------------------------------------------------------
      ls_prev <= line_state;
      if (line_state == ls_prev) seg_cnt <= seg_cnt + 1; else seg_cnt <= 32'd1;
      if (line_state == 2'd0 && !rx_active) se0_cnt <= se0_cnt + 1; else se0_cnt <= 32'd0;
      // idle: J at full speed (and while suspended), SE0 at high speed (7.1.7.4.2)
      idle_now = !rx_active && !(tstate != T_IDLE) &&
                 (((sstate == S_HS) && line_state == 2'd0) || ((sstate == S_FS || sstate == S_SUSP) && line_state == 2'd1));
      if (settle != 0) settle <= settle - 4'd1;
      else if (idle_now) idle_cnt <= idle_cnt + 1;
      else idle_cnt <= 32'd0;
      case (sstate)
        S_FS: begin
          if (se0_cnt >= SE0_MIN) begin
            // reset: default state, address 0, unconfigured
            addr <= 7'd0; addr_pend <= 1'b0; configured <= 1'b0; alt <= 1'b0; halt_o1 <= 1'b0; halt_i1 <= 1'b0; hs <= 1'b0;
            rwake_en <= 1'b0; wake_arm <= 1'b0;
            c_out_exp <= 1'b1; c_in_tog <= 1'b1; b_out_exp <= 1'b0; b_in_tog <= 1'b0; int_tog <= 1'b0; c_stage <= 3'd0; c_stall <= 1'b0;
            wr_ptr <= 11'd0; rd_ptr <= 11'd0; cnt <= 12'd0; zlp_pend <= 4'd0; await_ack <= 1'b0; tk_valid <= 1'b0; tstate <= T_IDLE; tx_valid <= 1'b0;
            scnt <= 32'd0; idle_cnt <= 32'd0;
            sstate <= (HS_CAP != 0) ? S_CW : S_RSTEND;
          end else if (idle_cnt >= SUSP_IDLE) begin
            // 3 ms of idle at full speed: suspend (SuspendM low)
            suspend_m <= 1'b0; sstate <= S_SUSP; tx_valid <= 1'b0; tstate <= T_IDLE;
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
            term_select <= 1'b0; op_mode <= 2'd0; hs <= 1'b1; sstate <= S_HS; idle_cnt <= 32'd0;
            c_out_exp <= 1'b1; c_in_tog <= 1'b1; b_out_exp <= 1'b0; b_in_tog <= 1'b0; int_tog <= 1'b0;
          end else if (scnt >= LISTEN_MAX) begin
            xcvr_select <= 2'd1; term_select <= 1'b1; op_mode <= 2'd0; sstate <= S_RSTEND;
          end
        end
        S_RSTEND: begin
          if (line_state != 2'd0) begin sstate <= S_FS; se0_cnt <= 32'd0; idle_cnt <= 32'd0; end
        end
        S_HS: begin
          // 3.1 ms of high-speed idle: a suspend or a reset. Revert to full speed (FS transceiver and termination) and look at the
          // line (7.1.7.6): J is a suspend, SE0 a reset (both handled in S_FS after SAMPLE_WAIT).
          if (idle_cnt >= SUSP_IDLE) begin
            xcvr_select <= 2'd1; term_select <= 1'b1; sstate <= S_FS; se0_cnt <= 32'd0; idle_cnt <= SUSP_IDLE - SAMPLE_WAIT; settle <= 4'd8;
          end
        end
        S_SUSP: begin
          if (wake_arm && rwake_en && idle_cnt >= ((fault == 4'd8) ? WAKE_IDLE_F : WAKE_IDLE)) begin
            sstate <= S_WAKE; scnt <= 32'd0;
          end else if (line_state == 2'd2 && seg_cnt >= SEG_MIN) begin
            // host resume: K for at least 20 ms; SuspendM goes high and the link waits for the end of the resume
            suspend_m <= 1'b1; sstate <= S_RSM; scnt <= 32'd0;
          end else if (se0_cnt >= SE0_MIN) begin
            // reset while suspended
            suspend_m <= 1'b1; sstate <= S_FS;
          end
        end
        S_WAKE: begin
          // remote wakeup: drive K (the chirp-K mechanism: OpMode 10, TXValid with data 0) for 3 ms, then wait for the resume to end
          scnt <= scnt + 1;
          if (scnt == 0) begin
            suspend_m <= 1'b1; xcvr_select <= 2'd0; term_select <= 1'b1; op_mode <= 2'd2;
          end
          if (scnt >= 2 && scnt < ((fault == 4'd7) ? WAKE_LEN_F : WAKE_LEN)) tx_valid <= 1'b1;
          if (scnt >= ((fault == 4'd7) ? WAKE_LEN_F : WAKE_LEN)) tx_valid <= 1'b0;
          if (scnt >= ((fault == 4'd7) ? WAKE_LEN_F : WAKE_LEN) + 2) begin
            op_mode <= 2'd0; xcvr_select <= 2'd1; term_select <= 1'b1; wake_arm <= 1'b0;
            sstate <= S_RSM; scnt <= 32'd0;
          end
        end
        S_RSM: begin
          // the end of the resume (the host's K, then its EOP): a high-speed device goes back to high speed (7.1.7.7)
          scnt <= scnt + 1;
          if (line_state != 2'd2 && scnt >= 4) begin
            idle_cnt <= 32'd0; se0_cnt <= 32'd0;
            if (hs) begin xcvr_select <= 2'd0; term_select <= 1'b0; sstate <= S_HS; end
            else sstate <= S_FS;
          end
        end
        default: sstate <= S_FS;
      endcase
    end
  end
endmodule
