// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// usb4_ll_ref: the SystemVerilog reference link partner (Port B, a Device Router / UFP) of the USB4 Logical Layer models. It speaks the lane / sideband pin interface of
// docs/ref/usb4-ll/README.md section 1 (the line unit of lclk: 132-bit Gen 3 block, LFPS level, electrical idle; the serial sideband pins at 1 Mb/s) and implements the
// clean-path subset the Carcilator runs need:
//   * the sideband channel: Start/Stop Symbols, DLE stuffing, CRC-16, the receive state machine of Table 4-14, AT Commands against registers 0, 1, 12, 13, Broadcast RT,
//     LT_Resume (USB4 4.1.1), Lane Initialization Phases 2 .. 4 as a Device Router (4.1.2), TxFFE status polling (4.1.2.5.1.2.1);
//   * Gen 2 (64b/66b, one 66-bit block per unit, 32-block SLOS) and Gen 3 (128b/132b) single lane without RS-FEC: SLOS1 / SLOS2 from PRBS11, TS1 / TS2 with the 23-bit scrambler, CL0 with Idle Packets (4.2.1.3, 4.3.1);
//   * CL1 and CL2 as a responding Port: CL1_ACK / CL2_ACK x 375 (Tables 4-50 / 4-49), transmitter off, CL_OFF, LFPS wake and re-training (4.2.1.6).
// Gen 4 (PAM3, RS(504,480), two lanes with the De-skew Block, the TS1 .. TS4 training with the LFPS handshake, the TxFFE register 14 flows, CL0 and the CL0s (RX) responder) is the
// lane engine usb4_ll_g4 (parameter GEN4 = 1); RS-FEC at Gen 2 / Gen 3, bonding, CL1 / CL2 at Gen 4 and the error-correction limits are exercised by the Rust partner (README section 7).
// +FAULT=n injects one local defect (the rule it breaks is in tools/usb4-ll/run_all.sh): 1 TS1 lane number, 2 sync bits 11b once, 3 four TS1 only, 4 no LT_Resume,
// 5 Gen 2 announced in the Broadcast RT, 6 SBTX high at once, 7 SLOS out of order, 8 CL1_ACK x 300, 9 LFPS response of 2 cycles, 10 no Phase 3 read; at Gen 4: 11 .. 18 (usb4_ll_g4).
`timescale 1ps/1ps

module usb4_ll_ref #(
  parameter integer TSCALE = 20,
  parameter integer GEN4 = 0
) (
  input  wire         clk,        // lclk: 6600 ps at Gen 3
  input  wire         rst_n,
  input  wire [2:0]   a_k0,
  input  wire [3:0]   a_s0,
  input  wire [127:0] a_d0,
  input  wire         a_f0,
  input  wire         a_sb,
  input  wire         a_ssc,
  input  wire [2:0]   a_k1,
  input  wire [127:0] a_d1,
  input  wire         a_f1,
  input  wire [15:0]  tick_ps,
  output wire [2:0]   b_k0,
  output wire [3:0]   b_s0,
  output wire [127:0] b_d0,
  output wire         b_f0,
  output wire [2:0]   b_k1,
  output wire [3:0]   b_s1,
  output wire [127:0] b_d1,
  output wire         b_f1,
  output reg          b_sb,
  output wire         b_ssc
);
  // lane 0 of the Gen 2 / Gen 3 engine; at Gen 4 the lane engine usb4_ll_g4 drives both lanes
  reg  [2:0]   g3_k0;
  reg  [3:0]   g3_s0;
  reg  [127:0] g3_d0;
  reg          g3_f0;
  wire [63:0]  tk = (tick_ps == 16'd0) ? 64'd6600 : {48'd0, tick_ps};
  wire [2:0]   g4_k0, g4_k1;
  wire [127:0] g4_d0, g4_d1;
  wire         g4_f0, g4_f1, g4_ssc, g4_cl0, g4_run;
  wire [31:0] g4_exits, g4_blocks;
  assign b_k0 = g4_run ? g4_k0 : g3_k0;
  assign b_s0 = g4_run ? 4'd0 : g3_s0;
  assign b_d0 = g4_run ? g4_d0 : g3_d0;
  assign b_f0 = g4_run ? g4_f0 : g3_f0;
  assign b_k1 = g4_run ? g4_k1 : 3'd0;
  assign b_s1 = 4'd0;
  assign b_d1 = g4_run ? g4_d1 : 128'd0;
  assign b_f1 = g4_run ? g4_f1 : 1'b0;
  assign b_ssc = g4_run ? g4_ssc : 1'b0;
  localparam [63:0] PS_CLK = 64'd6600;
  localparam [63:0] UI_PS  = 64'd1000000;

  integer fault;
  initial begin
    fault = 0;
    if ($value$plusargs("FAULT=%d", fault)) ;
  end

  reg [63:0] now;
  always @(posedge clk or negedge rst_n) if (!rst_n) now <= 64'd0; else now <= now + tk;

  // ---------------------------------------------------------------- SLOS table (wire order: bit 0 = first bit) ---------------------------------------------------
  reg [127:0] slos1 [0:15];
  reg [127:0] slos2 [0:15];
  reg [63:0]  slos1_g2 [0:31];   // 64b/66b: the 32 words of 64 bits of the same bit pattern (Table 4-35)
  reg [63:0]  slos2_g2 [0:31];
  reg         g2;            // the Link runs at Gen 2 (64b/66b)
  integer si, sj;
  reg [10:0] prb;
  reg prbo;
  initial begin
    prb = 11'h400;
    // 0b + 2047 bits of PRBS11, USB4 4.2.1.3.4.1: the pattern is the feedback bit of the generator (G(x) = x^11 + x^9 + 1, initial state 400h)
    for (si = 0; si < 16; si = si + 1) begin
      slos1[si] = 128'd0;
      for (sj = 0; sj < 128; sj = sj + 1) begin
        if (si == 0 && sj == 0) slos1[si][sj] = 1'b0;
        else begin
          prbo = prb[10] ^ prb[8];
          prb = {prb[9:0], prbo};
          slos1[si][sj] = prbo;
        end
      end
      slos2[si] = ~slos1[si];
    end
    for (si = 0; si < 16; si = si + 1) begin
      slos1_g2[2*si] = slos1[si][63:0]; slos1_g2[2*si+1] = slos1[si][127:64];
      slos2_g2[2*si] = ~slos1[si][63:0]; slos2_g2[2*si+1] = ~slos1[si][127:64];
    end
    g2 = 1'b0;
  end

  // ---------------------------------------------------------------- scrambler, OS constants --------------------------------------------------------------------
  function automatic [22:0] lfsr1(input [22:0] s);
    reg msb;
    begin
      msb = s[22];
      lfsr1 = {s[21:0], 1'b0};
      if (msb) lfsr1 = lfsr1 ^ 23'h210124;
      lfsr1[0] = lfsr1[0] ^ msb;
    end
  endfunction

  // 64-bit mask of the LFSR output (bit i = output i) and the state after 64 steps
  task automatic lfsr64(input [22:0] s, output [22:0] sn, output [63:0] m);
    integer i;
    reg [22:0] t;
    begin
      t = s;
      for (i = 0; i < 64; i = i + 1) begin
        m[i] = t[22];
        t = lfsr1(t);
      end
      sn = t;
    end
  endtask

  // wire-order 64-bit Ordered Sets (spec value with its bytes swapped); SCR = 0F2h
  function automatic [63:0] bswap64(input [63:0] v);
    bswap64 = {v[7:0], v[15:8], v[23:16], v[31:24], v[39:32], v[47:40], v[55:48], v[63:56]};
  endfunction
  function automatic [63:0] ts_word(input two, input [7:0] lane);
    reg [63:0] v;
    begin
      v = 64'd0;
      v[55:48] = lane;
      v[15:10] = two ? 6'b011001 : 6'b100110;
      v[9:0] = 10'h0F2;
      ts_word = bswap64(v);
    end
  endfunction
  localparam [53:0] C_CL1_REQ = {6'b111011, 16'b0000010001111011, 16'b0000010001111011, 16'b0000010001111011};
  localparam [53:0] C_CL2_REQ = {6'b111011, 16'b0000010010111011, 16'b0000010010111011, 16'b0000010010111000};
  localparam [53:0] C_CL1_ACK = {6'b101011, 16'b0000010001101011, 16'b0000010001101011, 16'b0000010001101011};
  localparam [53:0] C_CL2_ACK = {6'b101011, 16'b0000010010101011, 16'b0000010010101011, 16'b0000010010111100};
  localparam [53:0] C_CL_OFF  = {6'b000011, 16'b1111110000111111, 16'b1100001111111100, 16'b0011111111000100};
  function automatic [63:0] os_word(input [53:0] c);
    reg [63:0] v;
    begin
      v = {c, 10'h0F2};
      os_word = bswap64(v);
    end
  endfunction
  // scrambled-OS SCR bits are wire bits 48, 49 and 56 .. 63
  function automatic [63:0] scr_mask(input integer dummy);
    scr_mask = 64'hFF03_0000_0000_0000;
  endfunction

  // ---------------------------------------------------------------- CRC-16, sideband ----------------------------------------------------------------------------
  function automatic [15:0] crc_byte(input [15:0] c, input [7:0] b);
    integer i;
    reg [15:0] x;
    begin
      x = c ^ {8'd0, b};
      for (i = 0; i < 8; i = i + 1) x = x[0] ? ((x >> 1) ^ 16'hA001) : (x >> 1);
      crc_byte = x;
    end
  endfunction

  reg [7:0] txq [0:255];
  integer txq_w, txq_r;
  reg [7:0] cur_byte;
  reg       ser_active;
  integer   ser_bit;
  reg [63:0] ser_ph;
  reg       sb_idle_level;
  reg       sb_force_low;
  initial begin txq_w = 0; txq_r = 0; end

  task automatic q_byte(input [7:0] b);
    begin txq[txq_w[7:0]] = b; txq_w = txq_w + 1; end
  endtask
  task automatic q_data_byte(input [7:0] b);   // a Data or CRC Symbol equal to DLE is preceded by DLE
    begin if (b == 8'hFE) q_byte(8'hFE); q_byte(b); end
  endtask
  reg [15:0] qcrc;
  task automatic q_txn_begin(input [7:0] stx);
    begin q_byte(8'hFE); q_byte(stx); qcrc = crc_byte(16'hFFFF, stx); end
  endtask
  task automatic q_txn_data(input [7:0] b);
    begin q_data_byte(b); qcrc = crc_byte(qcrc, b); end
  endtask
  task automatic q_txn_end;
    begin q_data_byte(qcrc[7:0]); q_data_byte(qcrc[15:8]); q_byte(8'hFE); q_byte(8'h40); end
  endtask
  task automatic q_lt(input [7:0] lse);
    begin q_byte(8'hFE); q_byte(lse); q_byte(~lse); end
  endtask

  // serializer: one Symbol = start, 8 bits LSB first, stop; 1 us per bit
  always @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      ser_active <= 1'b0; ser_bit <= 0; ser_ph <= 64'd0; b_sb <= 1'b0; cur_byte <= 8'd0;
    end else begin
      if (sb_force_low) begin
        b_sb <= 1'b0; ser_active <= 1'b0;
      end else if (!ser_active) begin
        b_sb <= sb_idle_level;
        if (txq_r != txq_w) begin
          cur_byte <= txq[txq_r[7:0]]; txq_r <= txq_r + 1;
          ser_active <= 1'b1; ser_bit <= 0; ser_ph <= 64'd0; b_sb <= 1'b0;
        end
      end else begin
        if (ser_ph + tk >= UI_PS) begin
          ser_ph <= ser_ph + tk - UI_PS;
          if (ser_bit == 9) begin
            if (txq_r != txq_w) begin
              cur_byte <= txq[txq_r[7:0]]; txq_r <= txq_r + 1; ser_bit <= 0; b_sb <= 1'b0;
            end else begin
              ser_active <= 1'b0; b_sb <= sb_idle_level;
            end
          end else begin
            ser_bit <= ser_bit + 1;
            b_sb <= (ser_bit + 1 == 9) ? 1'b1 : cur_byte[ser_bit];
          end
        end else begin
          ser_ph <= ser_ph + tk;
        end
      end
    end
  end

  // ---------------------------------------------------------------- sideband receive ----------------------------------------------------------------------------
  reg        rx_prev;
  reg [63:0] rx_hi_ps;
  reg        rx_connected;
  reg        rx_sym;
  reg [63:0] rx_t0;
  integer    rx_nb;
  reg [9:0]  rx_bits;
  // state machine of Table 4-14: 0 Idle, 1 DLE1, 2 LT, 3 AT/RT, 4 DLE2
  integer    rs;
  reg [7:0]  rbuf [0:79];
  integer    rn;
  reg [7:0]  lse_store;
  reg        txn_valid;
  reg [7:0]  t_stx;
  reg [7:0]  t_data [0:79];
  integer    t_n;
  reg        t_is_lt;
  reg [7:0]  t_lse;

  task automatic rx_byte(input [7:0] b);
    reg [15:0] c;
    integer k;
    integer maxn;
    begin
      txn_valid = 1'b0;
      case (rs)
        0: if (b == 8'hFE) rs = 1;
        1: begin
             if (b == 8'hFE) rs = 1;
             else if (b[7:6] == 2'b10) begin lse_store = b; rs = 2; end
             else if (b[7:6] == 2'b00 || b[7:6] == 2'b01) begin rn = 0; rbuf[0] = b; rn = 1; rs = 3; end
             else rs = 0;
           end
        2: begin
             if (b == 8'hFE) rs = 1;
             else begin
               rs = 0;
               if (b == ~lse_store) begin txn_valid = 1'b1; t_is_lt = 1'b1; t_lse = lse_store; end
             end
           end
        3: begin
             maxn = (rbuf[0][7:5] == 3'b011) ? 5 : 69;
             if (b == 8'hFE) rs = 4;
             else if (rn < maxn) begin rbuf[rn] = b; rn = rn + 1; end
             else rs = 0;
           end
        4: begin
             maxn = (rbuf[0][7:5] == 3'b011) ? 5 : 69;
             if (b == 8'hFE && rn < maxn) begin rbuf[rn] = b; rn = rn + 1; rs = 3; end
             else if (b == 8'h40) begin
               rs = 0;
               if (rn >= 3) begin
                 c = 16'hFFFF;
                 for (k = 0; k < rn - 2; k = k + 1) c = crc_byte(c, rbuf[k]);
                 if (c == {rbuf[rn-1], rbuf[rn-2]}) begin
                   txn_valid = 1'b1; t_is_lt = 1'b0; t_stx = rbuf[0]; t_n = rn - 3;
                   for (k = 0; k < rn - 3; k = k + 1) t_data[k] = rbuf[k+1];
                 end
               end
             end
             else if (b[7:6] == 2'b00 || b[7:6] == 2'b01) begin rbuf[0] = b; rn = 1; rs = 3; end
             else rs = 0;
           end
        default: rs = 0;
      endcase
    end
  endtask

  // ---------------------------------------------------------------- registers, Lane Initialization -------------------------------------------------------------
  // Link Configuration (register 12, 3 bytes): bit 8 Enabling Request L0, bit 13 Gen 3 Support, bit 16 Sideband support
  reg [23:0] reg12;
  // Gen 4 TxFFE register 14 (Tables 4-21 .. 4-23): bytes 0, 1 Rx 0 / Rx 1, bytes 2, 3 Tx 0 / Tx 1 (written by the partner), and what this Port writes into the partner's register
  reg [7:0]  reg14 [0:3];
  reg [7:0]  g4_out [0:3];
  reg [1:0]  f_req, f_done, f_complete;
  reg        g4_write_due, at_wait;   // one AT Command at a time: the next waits for the Response (4.1.1.2.6)
  reg        g4_start;
  reg [7:0]  r14req, r14st, r14out;
  integer    g4l;
  reg [31:0] reg13;   // byte 0: Rx 0 status, byte 2: Tx 0 status
  integer    phase;   // 0 phase 1, 2, 3, 4, 5 lanes
  reg [63:0] t_p2;
  reg [63:0] t_hi;
  reg        hi_sent;
  reg [63:0] t_p3_at;
  reg [63:0] t_bc_last;
  integer    bc_tx, bc_rx;
  reg        read12_pending, read13_pending;
  reg        lanes_on;
  reg [63:0] t_poll;
  reg        poll_due;
  reg        rx_locked;
  reg        partner_active;
  reg        resume_sent;
  integer    gen_sel;

  task automatic send_resp(input [7:0] stx, input [7:0] reg_, input integer len, input [31:0] val, input wnr);
    integer k;
    begin
      q_txn_begin(stx);
      q_txn_data(reg_);
      q_txn_data({wnr, len[6:0]});
      for (k = 0; k < len; k = k + 1) q_txn_data(val[8*k +: 8]);
      q_txn_end;
    end
  endtask

  task automatic g4_write;
    begin
      q_txn_begin(8'h05); q_txn_data(8'd14); q_txn_data(8'h84);
      q_txn_data(g4_out[0]); q_txn_data(g4_out[1]); q_txn_data(g4_out[2]); q_txn_data(g4_out[3]);
      q_txn_end;
    end
  endtask
  // the reaction to a change of this Port's register 14 (written by the partner): Tables 4-21 .. 4-23, 4.1.2.5.1
  task automatic g4_react;
    reg changed;
    begin
      changed = 1'b0;
      for (g4l = 0; g4l < 2; g4l = g4l + 1) begin
        r14req = reg14[g4l]; r14out = g4_out[2 + g4l]; r14st = reg14[2 + g4l];
        if (r14req[7] && !r14out[6]) begin g4_out[2 + g4l] = 8'hC0 | {2'b00, r14req[5:0]}; changed = 1'b1; end
        else if (!r14req[7] && r14out[6]) begin g4_out[2 + g4l] = {2'b00, r14out[5:0]}; changed = 1'b1; end
        if (r14st[7] && !f_req[g4l]) begin f_req[g4l] = 1'b1; g4_out[g4l] = 8'h87; changed = 1'b1; end
        else if (f_req[g4l] && !f_done[g4l] && r14st[6] && r14st[5:0] == 6'd7) begin f_done[g4l] = 1'b1; g4_out[g4l] = 8'h07; changed = 1'b1; end
        else if (f_req[g4l] && f_done[g4l] && !r14st[6] && !f_complete[g4l]) begin f_complete[g4l] = 1'b1; reg14[2 + g4l] = {2'b00, r14st[5:0]}; end
      end
      if (changed) g4_write_due = 1'b1;
    end
  endtask

  task automatic handle_txn;
    reg [7:0] r;
    reg [7:0] l;
    begin
      if (t_is_lt) begin
        // LT_Fall / LT_Resume of the partner: nothing to do for the clean path
      end else if (t_stx == 8'h05) begin
        // AT Command
        r = t_data[0]; l = t_data[1];
        if (l[7] == 1'b0 && t_n == 2) begin
          case (r)
            8'd12: send_resp(8'h04, r, (l[6:0] < 3) ? l[6:0] : 3, {8'd0, reg12}, 1'b0);
            8'd13: send_resp(8'h04, r, (l[6:0] < 4) ? l[6:0] : 4, reg13, 1'b0);
            8'd0:  send_resp(8'h04, r, (l[6:0] < 4) ? l[6:0] : 4, 32'h0000_8086, 1'b0);
            8'd1:  send_resp(8'h04, r, (l[6:0] < 4) ? l[6:0] : 4, 32'h0000_0102, 1'b0);
            default: send_resp(8'h04, r, 0, 32'd0, 1'b0);
          endcase
        end else if (GEN4 != 0 && r == 8'd14 && l == 8'h84 && t_n == 6) begin
          // Gen 4 TxFFE register: bytes 0, 1 write mask BFh (bit 6 read only), bytes 2, 3 FFh
          reg14[0] = (reg14[0] & 8'h40) | (t_data[2] & 8'hBF); reg14[1] = (reg14[1] & 8'h40) | (t_data[3] & 8'hBF);
          reg14[2] = t_data[4]; reg14[3] = t_data[5];
          q_txn_begin(8'h04); q_txn_data(r); q_txn_data(8'h84); q_txn_data(8'h00); q_txn_end;
          if (phase >= 5) g4_react;   // before the transmitters start (Phase 4) the flows wait: the Broadcast RT cadence of tLaneParams stays free
        end else begin
          // writes are not supported by this partner: result code 01h, LEN 0 (Table 4-17)
          q_txn_begin(8'h04); q_txn_data(r); q_txn_data(8'h80); q_txn_data(8'h01); q_txn_end;
        end
      end else if (t_stx == 8'h04) begin
        // AT Response to our read
        at_wait = 1'b0;
        if (t_data[0] == 8'd12 && t_data[1] == 8'd3 && read12_pending) begin
          read12_pending = 1'b0;
          gen_sel = (t_data[3][5] == 1'b1) ? 3 : 2;   // Gen 3 Support of the partner (register 12 bit 13)
          if (GEN4 != 0 && t_data[4][2] && t_data[3][0] && t_data[3][1]) gen_sel = 4;   // Gen 4 Support (bit 18) and both Enabling Requests (Table 4-30)
          reg12[0] = 1'b1;                            // Enabling Decision (Lane 0)
          if (gen_sel == 4) reg12[1] = 1'b1;
          phase = 4;
          t_bc_last = 64'd0;
        end else if (t_data[0] == 8'd13 && t_data[1] == 8'd4 && read13_pending) begin
          read13_pending = 1'b0;
          if (t_data[4][7]) begin reg13[7:0] = 8'h70; rx_locked = 1'b1; end   // partner Tx Active: Rx Active | Rx Locked | Clock Switch Done
          if (!rx_locked) begin poll_due = 1'b1; t_poll = now + 64'd1000000 * 64'd1000 / TSCALE / 64'd1000; end
        end
      end else if (t_stx[7:5] == 3'b011) begin
        bc_rx = bc_rx + 1;
      end
    end
  endtask

  // sideband receive sampling
  always @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      rx_prev <= 1'b1; rx_hi_ps <= 64'd0; rx_connected <= 1'b0; rx_sym <= 1'b0; rx_t0 <= 64'd0; rx_nb <= 0; rx_bits <= 10'd0; rs = 0;
    end else begin
      rx_prev <= a_sb;
      if (a_sb) begin
        rx_hi_ps <= rx_hi_ps + tk;
        if (!rx_connected && rx_hi_ps >= 64'd30000000) rx_connected <= 1'b1;
      end else begin
        rx_hi_ps <= 64'd0;
      end
      if (!a_sb && rx_prev && rx_connected && !rx_sym) begin
        rx_sym <= 1'b1; rx_t0 <= now; rx_nb <= 0; rx_bits <= 10'd0;
      end
      if (rx_sym && now >= rx_t0 + rx_nb * UI_PS + UI_PS / 2) begin
        rx_bits[rx_nb] <= a_sb;
        rx_nb <= rx_nb + 1;
        if (rx_nb == 9) begin
          rx_sym <= 1'b0;
          if (a_sb) begin
            rx_byte({rx_bits[8:1]});
          end
        end
      end
    end
  end
  // note: rx_bits[8:1] holds data bits 7:0 (bit 9 is the stop bit just being sampled)

  // run the received Transaction handler right after a Symbol completed it
  always @(posedge clk) begin
    if (txn_valid) begin
      handle_txn;
      txn_valid = 1'b0;
    end
  end

  // ---------------------------------------------------------------- lane engine, Gen 3 ---------------------------------------------------------------------------
  // tx state: 0 off, 1 LOCK1, 2 LOCK2, 3 TS1, 4 TS2, 5 CL0, 6 CLx ack, 7 CLx idle (transmitter off), 8 LFPS response, 9 EI before SLOS1
  integer tx_st;
  integer slos_n;
  integer tx_slos1_full, tx_slos2_full, tx_ts1, tx_ts2;
  reg [22:0] tx_lfsr;
  reg [22:0] rx_lfsr;
  reg        rx_seeded;
  integer    rx_slos_run, rx_slos2_run, rx_ts1_run, rx_ts2_run;
  integer    lat_slos, lat_slos2, lat_ts1, lat_ts2;
  reg        lanes_rx;
  integer    ack_left, off_seen;
  integer    lfps_tx_left;
  integer    lfps_rx_cycles;
  reg        lfps_prev;
  reg [63:0] t_resp;
  integer    lfps_phase;
  reg [63:0] ei_until;
  integer    dat_n;
  reg [63:0] first_data_seen;
  reg [127:0] idle_sym;
  integer    idx;
  integer    clx_kind;
  reg        once_sync_fault;
  reg [22:0] ts_tmp;
  reg [63:0] mk;
  reg [63:0] w_lo, w_hi;
  integer    exits;

  initial begin
    idle_sym = 128'd0;
    for (idx = 0; idx < 16; idx = idx + 1) idle_sym[8*idx +: 8] = (idx % 4 == 0) ? 8'h08 : (idx % 4 == 1) ? 8'h01 : (idx % 4 == 2) ? 8'h00 : 8'h11;
  end

  // send one 132-bit block: kind 2 (BLK), sync 4 bits
  task automatic put_blk(input [3:0] s, input [127:0] d);
    begin
      g3_k0 <= 3'd2; g3_f0 <= 1'b0;
      if (g2) begin
        // 64b/66b: 2 sync bits (10b Ordered Set, 01b data, 11b only as a defect), 64 payload bits
        g3_s0 <= (s == 4'b1010) ? 4'b0010 : (s == 4'b0101) ? 4'b0001 : 4'b0011;
        g3_d0 <= {64'd0, d[63:0]};
      end else begin
        g3_s0 <= s; g3_d0 <= d;
      end
    end
  endtask
  function automatic [127:0] pick_slos1(input integer n);
    pick_slos1 = g2 ? {64'd0, slos1_g2[n]} : slos1[n];
  endfunction
  function automatic [127:0] pick_slos2(input integer n);
    pick_slos2 = g2 ? {64'd0, slos2_g2[n]} : slos2[n];
  endfunction
  task automatic put_ei;
    begin g3_k0 <= 3'd0; g3_s0 <= 4'd0; g3_d0 <= 128'd0; g3_f0 <= 1'b0; end
  endtask
  task automatic put_lfps(input lvl);
    begin g3_k0 <= 3'd1; g3_s0 <= 4'd0; g3_d0 <= {127'd0, lvl}; g3_f0 <= 1'b0; end
  endtask

  // scramble one 64-bit OS copy with the TX LFSR (SCR bits not scrambled, LFSR advances 64)
  task automatic tx_os_copy(input [63:0] w, output [63:0] o);
    reg [63:0] m;
    reg [22:0] sn;
    begin
      lfsr64(tx_lfsr, sn, m);
      tx_lfsr = sn;
      o = w ^ (m & ~scr_mask(0));
    end
  endtask
  task automatic tx_os(input [63:0] w);
    reg [63:0] a, b;
    begin
      tx_os_copy(w, a);
      if (g2) put_blk(4'b1010, {64'd0, a});
      else begin
        tx_os_copy(w, b);
        put_blk(4'b1010, {b, a});
      end
      if ($test$plusargs("SVDBG") && tx_ts1 < 2 && tx_st == 3) $display("SVTS1 %h w=%h", {b, a}, w);
    end
  endtask
  task automatic tx_data(input [127:0] d);
    reg [63:0] m1, m2;
    reg [22:0] sn;
    begin
      lfsr64(tx_lfsr, sn, m1);
      if (g2) begin
        tx_lfsr = sn;
        put_blk(4'b0101, {64'd0, d[63:0] ^ m1});
      end else begin
        lfsr64(sn, tx_lfsr, m2);
        put_blk(4'b0101, d ^ {m2, m1});
      end
    end
  endtask

  // receive side: classify one received block
  task automatic rx_block(input [3:0] s, input [127:0] d);
    reg [63:0] m, lo, hi, ulo, uhi;
    reg [22:0] sn;
    reg is_slos1, is_slos2, is_ts1, is_ts2, is_off, is_req, is_req2;
    integer q;
    reg [127:0] x;
    begin
      is_slos1 = 1'b0; is_slos2 = 1'b0; is_ts1 = 1'b0; is_ts2 = 1'b0; is_off = 1'b0; is_req = 1'b0; is_req2 = 1'b0;
      if (s == 4'b1010) begin
        for (q = 0; q < 16; q = q + 1) begin
          if (!g2 && d == slos1[q]) is_slos1 = 1'b1;
          if (!g2 && d == slos2[q]) is_slos2 = 1'b1;
        end
        for (q = 0; q < 32; q = q + 1) begin
          if (g2 && d[63:0] == slos1_g2[q]) is_slos1 = 1'b1;
          if (g2 && d[63:0] == slos2_g2[q]) is_slos2 = 1'b1;
        end
        if (is_slos1 || is_slos2) rx_seeded = 1'b0;
        else begin
          if (!rx_seeded) begin rx_lfsr = 23'h1FEEDD; rx_seeded = 1'b1; end
          lfsr64(rx_lfsr, sn, m); rx_lfsr = sn; ulo = d[63:0] ^ (m & ~scr_mask(0));
          if (g2) uhi = ulo;
          else begin lfsr64(rx_lfsr, sn, m); rx_lfsr = sn; uhi = d[127:64] ^ (m & ~scr_mask(0)); end
          if (ulo == uhi) begin
            if (ulo == ts_word(1'b0, 8'd0)) is_ts1 = 1'b1;
            if (ulo == ts_word(1'b1, 8'd0)) is_ts2 = 1'b1;
            if (ulo == os_word(C_CL_OFF)) is_off = 1'b1;
            if (ulo == os_word(C_CL1_REQ)) is_req = 1'b1;
            if (ulo == os_word(C_CL2_REQ)) is_req2 = 1'b1;
          end
        end
      end else if (s == 4'b0101) begin
        if (g2) begin lfsr64(rx_lfsr, sn, m); rx_lfsr = sn; end
        else begin lfsr64(rx_lfsr, sn, m); lfsr64(sn, rx_lfsr, hi); end
      end
      // counters
      rx_slos_run = (is_slos1 || is_slos2) ? rx_slos_run + 1 : 0;
      rx_slos2_run = is_slos2 ? rx_slos2_run + 1 : 0;
      rx_ts1_run = is_ts1 ? rx_ts1_run + 1 : 0;
      rx_ts2_run = is_ts2 ? rx_ts2_run + 1 : 0;
      if (rx_slos_run > lat_slos) lat_slos = rx_slos_run;
      if (rx_slos2_run > lat_slos2) lat_slos2 = rx_slos2_run;
      if (rx_ts1_run > lat_ts1) lat_ts1 = rx_ts1_run;
      if (rx_ts2_run > lat_ts2) lat_ts2 = rx_ts2_run;
      if ((is_req || is_req2) && tx_st == 5 && clx_kind == 0) begin clx_kind = is_req2 ? 2 : 1; ack_left = (fault == 8) ? 300 : 375; tx_st = 6; end
      if (is_off && (tx_st == 6 || tx_st == 7)) off_seen = 1;
    end
  endtask

  task automatic reset_counters;
    begin
      rx_slos_run = 0; rx_slos2_run = 0; rx_ts1_run = 0; rx_ts2_run = 0; lat_slos = 0; lat_slos2 = 0; lat_ts1 = 0; lat_ts2 = 0;
    end
  endtask

  integer last_st;
  initial last_st = -1;
  always @(posedge clk) if ($test$plusargs("SVDBG") && tx_st != last_st) begin last_st = tx_st; $display("SVST t=%0t tx_st=%0d phase=%0d lat_slos=%0d lat_s2=%0d lat_ts1=%0d lat_ts2=%0d locked=%0d", $time, tx_st, phase, lat_slos, lat_slos2, lat_ts1, lat_ts2, rx_locked); end
  // main lane clock
  reg [63:0] t_start_lanes;
  reg [22:0] sn_tmp;
  reg [63:0] m_tmp;
  integer    ts_lane;
  always @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      phase <= 0; reg12 = 24'h010000 | 24'h002100 | ((GEN4 != 0) ? 24'h040200 : 24'h000000);
      g4_start = 1'b0; g4_write_due = 1'b0; at_wait = 1'b0; f_req = 2'b00; f_done = 2'b00; f_complete = 2'b00;
      for (g4l = 0; g4l < 4; g4l = g4l + 1) begin reg14[g4l] = 8'd0; g4_out[g4l] = 8'd0; end reg13 = 32'd0; hi_sent = 1'b0; sb_idle_level <= 1'b0; sb_force_low <= 1'b0;
      bc_tx = 0; bc_rx = 0; read12_pending = 1'b0; read13_pending = 1'b0; lanes_on = 1'b0; rx_locked = 1'b0; resume_sent = 1'b0; gen_sel = 3; poll_due = 1'b0;
      t_p2 = 64'd0; t_bc_last = 64'd0; t_p3_at = 64'd0; t_hi = 64'd0; tx_st = 0; slos_n = 0; tx_slos1_full = 0; tx_slos2_full = 0; tx_ts1 = 0; tx_ts2 = 0;
      tx_lfsr = 23'h1FEEDD; rx_lfsr = 23'h1FEEDD; rx_seeded = 1'b0; ack_left = 0; off_seen = 0; lfps_tx_left = 0; lfps_rx_cycles = 0; lfps_prev = 1'b0; clx_kind = 0;
      lanes_rx = 1'b0; ei_until = 64'd0; first_data_seen = 64'd0; dat_n = 0; once_sync_fault = 1'b0; lfps_phase = 0; exits = 0; t_resp = 64'd0; t_start_lanes = 64'd0;
      g3_k0 <= 3'd0; g3_s0 <= 4'd0; g3_d0 <= 128'd0; g3_f0 <= 1'b0;
      reset_counters;
    end else begin
      // ---------------- Lane Initialization (Device Router) ----------------
      if (phase == 0) begin
        // Phase 1 is complete at once (no PD in the testbench); Phase 2: a Device Router drives SBTX high after tConnectRx of high SBRX (4.1.2.2)
        if (rx_connected || fault == 6) begin sb_idle_level <= 1'b1; hi_sent = 1'b1; phase = 2; t_hi = now; end
      end else if (phase == 2) begin
        if (now >= t_hi + 64'd60000000) begin   // 60 us: the DFP is out of Phase 2, then Phase 3
          phase = 3; t_p2 = now;
          if (fault == 10) begin gen_sel = 3; reg12[0] = 1'b1; phase = 4; t_bc_last = 64'd0; end
          else begin read12_pending = 1'b1; q_txn_begin(8'h05); q_txn_data(8'd12); q_txn_data(8'd3); q_txn_end; end
        end
      end else if (phase == 4) begin
        if (t_bc_last == 64'd0 || now >= t_bc_last + 64'd150000000) begin
          q_txn_begin(8'h61); q_txn_data((gen_sel == 4) ? 8'h05 : 8'h09); q_txn_data((gen_sel == 4) ? 8'h43 : ((fault == 5) ? 8'h11 : ((gen_sel == 3) ? 8'h21 : 8'h11))); q_txn_end;
          bc_tx = bc_tx + 1; t_bc_last = now;
        end
        // transmitters start after tLTPhase4 (25 ms / TSCALE), two Broadcast RT sent and one received
        if (!lanes_on && bc_tx >= 2 && bc_rx >= 1 && now >= t_p2 + (64'd25000000000 / TSCALE) + 64'd200000000) begin
          lanes_on = 1'b1; phase = 5;
          if (gen_sel == 4) begin
            // Gen 4: Start TxFFE in the partner's Tx Status bytes of both lanes (4.1.2.4 step 4a), no LT_Resume, the lane engine starts the LFPS handshake
            g4_out[2] = 8'h80; g4_out[3] = 8'h80; g4_write_due = 1'b1; g4_react; g4_start = 1'b1;
          end else begin
            tx_st = 1; slos_n = 0; tx_slos1_full = 0; reg13[23:16] = 8'h80; g2 = (gen_sel == 2);
            if (fault != 4) begin q_lt(8'h80 | 8'h02); end
            read13_pending = 1'b1; q_txn_begin(8'h05); q_txn_data(8'd13); q_txn_data(8'd4); q_txn_end;
            lanes_rx = 1'b1; reset_counters;
          end
        end
      end
      if (g4_write_due && !at_wait) begin g4_write; at_wait = 1'b1; g4_write_due = 1'b0; end
      if (poll_due && now >= t_poll && !read13_pending) begin
        poll_due = 1'b0; read13_pending = 1'b1; q_txn_begin(8'h05); q_txn_data(8'd13); q_txn_data(8'd4); q_txn_end;
      end

      // ---------------- lane receive ----------------
      if (a_k0 == 3'd1) begin
        if (a_d0[0] && !lfps_prev) lfps_rx_cycles = lfps_rx_cycles + 1;
        lfps_prev = a_d0[0];
      end else begin
        lfps_prev = 1'b0;
      end
      if (lanes_rx && a_k0 == 3'd2 && (tx_st == 1 || tx_st == 2 || tx_st == 3 || tx_st == 4 || tx_st == 5 || tx_st == 6))
        rx_block(g2 ? ((a_s0[1:0] == 2'b10) ? 4'b1010 : (a_s0[1:0] == 2'b01) ? 4'b0101 : 4'b1111) : a_s0, a_d0);

      // ---------------- lane transmit ----------------
      case (tx_st)
        0: put_ei;
        1: begin  // LOCK1
             if (fault == 7 && slos_n == 3 && tx_slos1_full == 0) put_blk(4'b1010, pick_slos1(9));
             else put_blk(4'b1010, pick_slos1(slos_n));
             if (slos_n == (g2 ? 31 : 15)) begin
               slos_n <= 0; tx_slos1_full = tx_slos1_full + 1;
               if (lat_slos >= 2 && tx_slos1_full >= 2 && rx_locked) begin tx_st = 2; tx_slos2_full = 0; slos_n <= 0; end
             end else slos_n <= slos_n + 1;
           end
        2: begin  // LOCK2
             put_blk(4'b1010, pick_slos2(slos_n));
             if (slos_n == (g2 ? 31 : 15)) begin
               slos_n <= 0;
               if (lat_slos2 >= 2) tx_slos2_full = tx_slos2_full + 1;
               if (lat_slos2 >= 2 && tx_slos2_full >= 2) begin tx_st = 3; tx_ts1 = 0; tx_lfsr = 23'h1FEEDD; end
             end else slos_n <= slos_n + 1;
           end
        3: begin  // TS1
             ts_lane = (fault == 1) ? 1 : 0;
             tx_os(ts_word(1'b0, ts_lane[7:0]));
             tx_ts1 = tx_ts1 + 1;
             if (lat_ts1 >= 2 && tx_ts1 >= ((fault == 3) ? 4 : (g2 ? 32 : 16))) begin tx_st = 4; tx_ts2 = 0; end
           end
        4: begin  // TS2
             tx_os(ts_word(1'b1, 8'd0));
             tx_ts2 = tx_ts2 + 1;
             if (lat_ts2 >= 2 && tx_ts2 >= (g2 ? 16 : 8)) begin tx_st = 5; dat_n = 0; end
           end
        5: begin  // CL0
             if (fault == 2 && !once_sync_fault && dat_n == 40) begin once_sync_fault = 1'b1; put_blk(4'b1111, idle_sym); end
             else tx_data(idle_sym);
             dat_n = dat_n + 1;
           end
        6: begin  // CL1_ACK / CL2_ACK x 375 (the responder, 4.2.1.6.1.2), then the transmitter is off
             tx_os(os_word((clx_kind == 2) ? C_CL2_ACK : C_CL1_ACK));
             ack_left = ack_left - 1;
             if (ack_left == 0) begin tx_st = 7; lfps_rx_cycles = 0; t_resp = 64'd0; lfps_tx_left = 0; end
           end
        7: begin  // CL1: transmitter idle; LFPS from the partner starts the exit
             put_ei;
             lanes_rx = 1'b1;
             if (lfps_rx_cycles >= 2 && t_resp == 64'd0) t_resp = now + 64'd10000000;   // respond within tWarmUpCL1 (21 us)
             if (t_resp != 64'd0 && now >= t_resp) begin tx_st = 8; lfps_tx_left = (fault == 9) ? 2 : 8; lfps_phase = 0; end
           end
        8: begin  // response LFPS: 3 clocks high, 3 low per cycle
             if (lfps_phase < 3) put_lfps(1'b1); else put_lfps(1'b0);
             lfps_phase = lfps_phase + 1;
             if (lfps_phase == 6) begin
               lfps_phase = 0; lfps_tx_left = lfps_tx_left - 1;
               if (lfps_tx_left == 0) begin tx_st = 9; ei_until = now + 64'd100000 + 64'd13200; end
             end
           end
        9: begin  // tPreData of idle, then SLOS1 / Training.LOCK1
             put_ei;
             if (now >= ei_until) begin
               tx_st = 1; slos_n = 0; tx_slos1_full = 0; reset_counters; rx_seeded = 1'b0; clx_kind = 0; off_seen = 0; exits = exits + 1; lfps_rx_cycles = 0;
             end
           end
        default: put_ei;
      endcase
      // after CL_OFF is seen in state 6 the receiver is off; transitions of the ACK count finish in state 7
      if (tx_st == 7) begin end
    end
  end

  // ---------------------------------------------------------------- Gen 4 lane engine -----------------------------------------------------------------------------
  usb4_ll_g4 g4 (
    .clk(clk), .rst_n(rst_n), .now(now), .tick(tick_ps), .start(g4_start), .flows_done(f_complete == 2'b11), .fault(fault[7:0]),
    .a_k0(a_k0), .a_k1(a_k1), .a_d0(a_d0), .a_d1(a_d1), .a_f0(a_f0), .a_f1(a_f1),
    .g_k0(g4_k0), .g_k1(g4_k1), .g_d0(g4_d0), .g_d1(g4_d1), .g_f0(g4_f0), .g_f1(g4_f1), .g_ssc(g4_ssc), .cl0(g4_cl0), .running(g4_run), .n_exits(g4_exits), .n_blocks(g4_blocks));
endmodule
