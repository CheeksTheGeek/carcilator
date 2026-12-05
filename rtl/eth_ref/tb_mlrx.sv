// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH multi-lane PCS receive side (IEEE 802.3-2022 82.2.19.3 Figures 82-12 .. 82-14): the reference transmit side (eth_ml_tx.sv: PCS lanes with alignment markers, lane skew) drives the
// line; a line injector corrupts the sync headers of lane INJ_LANE for INJ_N consecutive blocks from block INJ_AT and the markers of lane AM_LANE (a different marker, valid in shape) for AM_N
// consecutive marker periods from the marker number AM_AT; the reference receiver (eth_ml_rx.sv) shows rx_block_lock, am_lock per lane and align_status; the Carcilator monitor eth_mlrx_mon
// compares them with the diagrams of crates/eth (`RxJudge`: ETH-L8 lane block lock, ETH-L6 alignment marker lock, ETH-L7 deskew status).
//
//   LANES 4 / 20, MAXR blocks per lane   +SKEW_LANE +SKEW_N (lane SKEW_LANE is SKEW_N blocks late on the line)   +INJ_LANE +INJ_AT +INJ_N +AM_LANE +AM_AT +AM_N
//   the receiver: +BLG +BLI +BLW (block lock 64 / 65 / 1024) +AMI (4) +AMP (16384) +SKEWBLK (28 / 14)
`timescale 1ps/1ps

module tb;
  parameter int LANES = 4;
  parameter longint MAXR = 100000;
  parameter longint WATCH_US = 4000;

  logic clk = 1'b0;
  always #3200 clk = ~clk;
  logic rst_n = 1'b0;
  initial #100000 rst_n = 1'b1;

  integer fv, inj_lane, inj_at, inj_n, am_lane, am_at, am_n, skew_lane, skew_n;
  initial begin
    skew_lane = 1; skew_n = 0;
    if ($value$plusargs("SKEW_LANE=%d", fv)) skew_lane = fv;
    if ($value$plusargs("SKEW_N=%d", fv)) skew_n = fv;
    inj_lane = 1; inj_at = -1; inj_n = 0; am_lane = 1; am_at = -1; am_n = 0;
    if ($value$plusargs("INJ_LANE=%d", fv)) inj_lane = fv;
    if ($value$plusargs("INJ_AT=%d", fv)) inj_at = fv;
    if ($value$plusargs("INJ_N=%d", fv)) inj_n = fv;
    if ($value$plusargs("AM_LANE=%d", fv)) am_lane = fv;
    if ($value$plusargs("AM_AT=%d", fv)) am_at = fv;
    if ($value$plusargs("AM_N=%d", fv)) am_n = fv;
  end

  wire [2*LANES-1:0] hdr0;
  wire [64*LANES-1:0] data0;
  eth_ml_tx #(.LANES(LANES), .ROT(0), .SKEW_LANE(1), .SKEW_N(0)) tx (.clk(clk), .rst_n(rst_n), .fault(8'd0), .pull(1'b0), .hdr(hdr0), .data(data0), .am_round());

  // the line: lane skew_lane is skew_n blocks late
  reg [65:0] dl [0:63];
  integer wp, di;
  initial begin wp = 0; for (di = 0; di < 64; di = di + 1) dl[di] = 66'd0; end
  always @(posedge clk) begin
    dl[wp % 64] <= {hdr0[2 * skew_lane +: 2], data0[64 * skew_lane +: 64]};
    wp <= wp + 1;
  end
  wire [65:0] late = dl[(wp + 64 - skew_n) % 64];
  reg [2*LANES-1:0] hdr;
  reg [64*LANES-1:0] data;
  always @* begin
    hdr = hdr0;
    data = data0;
    if (skew_n > 0) begin
      hdr[2 * skew_lane +: 2] = late[65:64];
      data[64 * skew_lane +: 64] = late[63:0];
    end
  end

  // the line injector
  integer rnd_n, am_idx;
  initial begin rnd_n = 0; am_idx = 0; end
  wire [63:0] lane_am = data[64 * am_lane +: 64];
  wire is_am = (hdr[2 * am_lane] == 1'b1) && (hdr[2 * am_lane + 1] == 1'b0) && (lane_am[39:32] == ~lane_am[7:0]) && (lane_am[47:40] == ~lane_am[15:8]) && (lane_am[55:48] == ~lane_am[23:16]) && (lane_am[63:56] == ~lane_am[31:24]);
  always @(posedge clk) if (rst_n) begin
    rnd_n <= rnd_n + 1;
    if (is_am) am_idx <= am_idx + 1;
  end
  logic [2*LANES-1:0] hdr_i;
  logic [64*LANES-1:0] data_i;
  always @* begin
    hdr_i = hdr;
    data_i = data;
    if (rnd_n >= inj_at && rnd_n < inj_at + inj_n) hdr_i[2 * inj_lane +: 2] = 2'b00;
    if (is_am && am_idx >= am_at && am_idx < am_at + am_n) begin
      data_i[64 * am_lane +: 8] = data[64 * am_lane +: 8] ^ 8'h01;
      data_i[64 * am_lane + 32 +: 8] = data[64 * am_lane + 32 +: 8] ^ 8'h01;
    end
  end

  wire [LANES-1:0] bl, aml;
  wire align;
  eth_ml_rx #(.LANES(LANES)) rx (.clk(clk), .hdr(hdr_i), .data(data_i), .block_lock(bl), .am_lock(aml), .align_status(align));

  wire [31:0] viol;
  wire done;
  generate
    if (LANES == 4) begin : g4
      eth_mlrx_mon4 #(.MAXR(MAXR)) mon (.clk(clk), .hdr(hdr_i), .data(data_i), .bl(bl), .aml(aml), .align(align), .viol(viol), .done(done));
    end else begin : g20
      eth_mlrx_mon20 #(.MAXR(MAXR)) mon (.clk(clk), .hdr(hdr_i), .data(data_i), .bl(bl), .aml(aml), .align(align), .viol(viol), .done(done));
    end
  endgenerate

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
