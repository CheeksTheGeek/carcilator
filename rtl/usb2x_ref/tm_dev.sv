// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Test-mode controller of a high-speed port (USB 2.0 7.1.20, 9.4.9): the RTL twin of the Rust `TmDevice` (crates/usb/src/tm.rs).
// One tick = TICK_PS (100 ns). SetFeature(TEST_MODE) arrives as a one-tick request with the selector; the controller answers
// (acc_v, acc), enters the mode 1 ms later, and leaves it only on a power cycle.
//   a (bench -> RTL): [0] req_v [8:1] sel [9] req_ok [10] pwr_cycle [11] bus_reset [12] tok_v [13] tok_in [20:14] tok_addr [24:21] tok_ep
//                     [25] tok_crc_ok [26] hub (the port is a downstream facing hub port)
//   b (RTL -> bench): [0] acc_v [1] acc [4:2] mode (selector, 0 none) [5] nak_v [6] pkt_v [7] pkt_bad [9:8] line (1 J, 2 K) [10] exited
// fault: 1 mode entry after 3.5 ms (TM-5), 2 NAK to an IN token with a bad CRC (TM-1), 3 no NAK to an addressed IN (TM-1),
//        4 test packet gap 130 us (TM-4), 5 accepts reserved selector 9 (TM-2), 6 leaves the mode on a bus reset (TM-6),
//        7 flipped bit in the test packet (TM-7), 8 K in Test_J for one tick (TM-8), 9 an upstream port accepts Test_Force_Enable (TM-3),
//        10 refuses selector 1 (TM-2).
`timescale 1ps/1ps

module tm_dev #(
  parameter int TICK_PS = 100000
) (
  input  logic        clk,
  input  logic        rst,
  input  logic [31:0] a,
  output logic [31:0] b,
  input  logic [3:0]  fault
);
  localparam int TPU = 1000000 / TICK_PS;
  localparam int ENTRY_TICKS = 1000 * TPU;
  localparam int ENTRY_LATE = 3500 * TPU;
  localparam int GAP_TICKS = 60 * TPU;
  localparam int GAP_LATE = 130 * TPU;

  wire        req_v = a[0];
  wire [7:0]  sel = a[8:1];
  wire        req_ok = a[9];
  wire        pwr_cycle = a[10];
  wire        bus_reset = a[11];
  wire        tok_v = a[12];
  wire        tok_in = a[13];
  wire [6:0]  tok_addr = a[20:14];
  wire [3:0]  tok_ep = a[24:21];
  wire        tok_crc_ok = a[25];
  wire        hub = a[26];

  logic [7:0]  pending, mode;
  logic [31:0] cnt, pkt_cnt, line_cnt;

  logic        valid, respond;
  logic        o_acc_v, o_acc, o_nak, o_pkt, o_bad, o_exit;
  logic [7:0]  n_pending, n_mode;
  logic [31:0] n_cnt, n_pkt_cnt, n_line_cnt;
  logic [1:0]  o_line;

  always_comb begin
    n_pending = pending; n_mode = mode; n_cnt = cnt; n_pkt_cnt = pkt_cnt; n_line_cnt = line_cnt;
    o_acc_v = 1'b0; o_acc = 1'b0; o_nak = 1'b0; o_pkt = 1'b0; o_bad = 1'b0; o_exit = 1'b0; o_line = 2'd0;
    valid = 1'b0; respond = 1'b0;
    if (pwr_cycle) begin
      n_mode = 8'd0; n_pending = 8'd0; n_cnt = 32'd0; o_exit = 1'b1;
    end else begin
      if (req_v) begin
        valid = (sel >= 8'd1 && sel <= 8'd4) || (sel == 8'd5 && (hub || fault == 4'd9));
        if (fault == 4'd5 && sel == 8'd9) valid = 1'b1;
        if (fault == 4'd10 && sel == 8'd1) valid = 1'b0;
        valid = valid && req_ok;
        o_acc_v = 1'b1; o_acc = valid;
        if (valid) begin n_pending = sel; n_cnt = 32'd0; end
      end
      if (n_pending != 8'd0) begin
        n_cnt = n_cnt + 1;
        if (n_cnt >= ((fault == 4'd1) ? ENTRY_LATE : ENTRY_TICKS)) begin
          n_mode = n_pending; n_pending = 8'd0; n_pkt_cnt = 32'd0; n_line_cnt = 32'd0;
        end
      end
      if (fault == 4'd6 && bus_reset && n_mode != 8'd0) begin
        n_mode = 8'd0; o_exit = 1'b1;
      end
      if (n_mode == 8'd4) begin
        n_pkt_cnt = n_pkt_cnt + 1;
        if (n_pkt_cnt >= ((fault == 4'd4) ? GAP_LATE : GAP_TICKS)) begin
          o_pkt = 1'b1; o_bad = (fault == 4'd7); n_pkt_cnt = 32'd0;
        end
      end
      if (n_mode == 8'd3 && tok_v && tok_in) begin
        respond = tok_crc_ok && tok_addr == 7'd5 && tok_ep <= 4'd3;
        if (fault == 4'd2) respond = respond || !tok_crc_ok;
        if (fault == 4'd3) respond = 1'b0;
        o_nak = respond;
      end
    end
    if (n_mode == 8'd1 || n_mode == 8'd2) begin
      n_line_cnt = n_line_cnt + 1;
      o_line = n_mode[1:0];
      if (fault == 4'd8 && n_mode == 8'd1 && n_line_cnt == 32'd300) o_line = 2'd2;
    end
  end

  always_ff @(posedge clk) begin
    if (rst) begin
      pending <= 8'd0; mode <= 8'd0; cnt <= 32'd0; pkt_cnt <= 32'd0; line_cnt <= 32'd0; b <= 32'd0;
    end else begin
      pending <= n_pending; mode <= n_mode; cnt <= n_cnt; pkt_cnt <= n_pkt_cnt; line_cnt <= n_line_cnt;
      b <= {21'd0, o_exit, o_line, o_bad, o_pkt, o_nak, n_mode[2:0], o_acc, o_acc_v};
    end
  end
endmodule
