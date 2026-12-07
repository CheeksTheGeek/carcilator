// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// OSS bench: hamsternz/DisplayPort_Verilog (an open DisplayPort source: AUX channel + EDID / DPCD reading, link training, scrambler, video test stream)
// against our DisplayPort sink and checker (dp_sink, crates/dp-carc). The design's top level (src/top_level_nexys_video.v) wraps an Artix-7 GTP
// transceiver bank (Xilinx primitives); this bench is that top level with the transceiver bank replaced at its documented boundary: the design hands the
// transceiver 20 bits per lane per symbol clock (two 10-bit characters {force-disparity, K, data[7:0]}, the transceiver's 8b/10b encoder does the rest), and
// the sink takes one 9-bit logical symbol per lane per link clock. Everything else is the design's own: channel_management (HPD, AUX, EDID, DPCD, link
// training state machine), the test stream, main_stream_processing (idle pattern, scrambler reset, scrambler, training patterns, lane skew), unmodified.
//
//   lclk (270 MHz link symbol clock, HBR) = 2 x the design's symbol clock (135 MHz = 20 bits per lane at 2.7 Gbit/s)
//   AUX: the design's single-ended line (auxch_out / auxch_tri / auxch_in) is the sink's line-level AUX
//   Drive levels: the design's one-hot swing (0.4 / 0.6 / 0.8 V) and pre-emphasis (0 / 3.5 / 6 dB) select levels 0..2 on every lane (tx_vs / tx_pe)
// Output: the sink's "DP E2E PASS|FAIL [...]" and "DP RULES [...]" lines (the sink ends the run), or a watchdog failure.
`timescale 1ps/1ps

module tb;
  parameter int LANES = 2;
  parameter int FRAMES = 0;           // 0: the run ends shortly after the link training; >= 1: the sink also judges the video it receives (its bit-exact frame comparison fails against this design's test pattern, the rules it reports are what is read)
  parameter int DPCD_REV = 20;        // DPCD revision of the sink (0x14), 17 (0x11): a DisplayPort 1.1 sink
  parameter int ENH_FRAME = 1;        // ENHANCED_FRAME_CAP of the sink
  parameter int FOREIGN = 0;          // 1: the sink expects this design's documented 800x600 stream (MSA fields and grey pixels) instead of its own test pattern
  parameter int TPS34 = 1;            // 1: the sink supports TPS3 and TPS4 (the sink model's default), 0: only TPS1 / TPS2 (a DisplayPort 1.1 era sink)
  parameter longint WATCH_MS = 40;   // (the video runs set -GWATCH_MS: an 800x600 frame is 16.6 ms of link time)

  logic clk100 = 1'b0;
  always #5000 clk100 = ~clk100;
  logic lclk = 1'b0;
  always #1852 lclk = ~lclk;                 // 270 MHz (269.98 MHz)
  logic sym_clk = 1'b0;                      // the design's symbol clock: lclk / 2, edges aligned with lclk's
  always @(posedge lclk) sym_clk <= ~sym_clk;

  wire hpd, aux_rx, aux_rx_oe;
  wire auxch_out, auxch_tri;
  wire auxch_in = aux_rx_oe ? aux_rx : 1'b0;

  wire tx_clock_train, tx_align_train, tx_link_established;
  wire [3:0] tx_powerup_channel;
  wire preemp_0p0, preemp_3p5, preemp_6p0, swing_0p4, swing_0p6, swing_0p8;
  wire [2:0] stream_channel_count;
  wire [72:0] msa_merged_data;
  wire test_signal_ready;
  wire [79:0] tx_symbols;
  wire [7:0] debug_cm;

  // the transceiver bank's status feedback: a lane is running 20 us after it was powered up
  logic [3:0] tx_running = 4'd0;
  always @(tx_powerup_channel) tx_running <= #20000000 tx_powerup_channel;

  test_source i_test_source (.clk(sym_clk), .stream_channel_count(stream_channel_count), .ready(test_signal_ready), .data(msa_merged_data));
  main_stream_processing i_main_stream_processing (
    .symbol_clk(sym_clk), .tx_link_established(tx_link_established), .source_ready(test_signal_ready), .tx_clock_train(tx_clock_train),
    .tx_align_train(tx_align_train), .in_data(msa_merged_data), .tx_symbols(tx_symbols));
  channel_management i_channel_management (
    .clk100(clk100), .debug(debug_cm), .hpd(hpd), .auxch_in(auxch_in), .auxch_out(auxch_out), .auxch_tri(auxch_tri),
    .stream_channel_count(stream_channel_count), .source_channel_count(3'b010), .tx_clock_train(tx_clock_train), .tx_align_train(tx_align_train),
    .tx_powerup_channel(tx_powerup_channel), .tx_preemp_0p0(preemp_0p0), .tx_preemp_3p5(preemp_3p5), .tx_preemp_6p0(preemp_6p0),
    .tx_swing_0p4(swing_0p4), .tx_swing_0p6(swing_0p6), .tx_swing_0p8(swing_0p8), .tx_running(tx_running), .tx_link_established(tx_link_established));

  // transceiver boundary -> logical symbols: the 80-bit word is captured once per symbol clock (before the design updates it), then played out as its
  // first and second character on the two lclk cycles that follow (sym_clk is the pre-update value at the lclk edge)
  logic [79:0] cap = 80'd0;
  always @(posedge sym_clk) cap <= tx_symbols;
  logic [31:0] ml_d = 32'd0;
  logic [3:0] ml_k = 4'd0;
  always @(posedge lclk) begin
    for (int l = 0; l < 4; l++) begin
      ml_d[8*l +: 8] <= sym_clk ? cap[20*l +: 8] : cap[20*l + 10 +: 8];
      ml_k[l]        <= sym_clk ? cap[20*l + 8]  : cap[20*l + 18];
    end
  end
  wire ml_on = |tx_powerup_channel[LANES-1:0];
  wire [3:0] vs = swing_0p8 ? 4'd2 : swing_0p6 ? 4'd1 : 4'd0;
  wire [3:0] pe = preemp_6p0 ? 4'd2 : preemp_3p5 ? 4'd1 : 4'd0;

  dp_sink #(.LANES(LANES), .CODING(0), .SINK_RATE(8'h0a), .SINK_LANES(LANES), .CR_MAX_RATE(8'h0a), .EQ_MAX_RATE(8'h0a), .EQ_MAX_LANES(LANES), .TPS3(TPS34), .TPS4(TPS34), .DPCD_REV(DPCD_REV), .ENH_FRAME(ENH_FRAME), .FRAMES(FRAMES), .FOREIGN(FOREIGN)) sink (
    .lclk(lclk), .ml_on(ml_on), .ml_d(ml_d), .ml_k(ml_k), .ml_w0(32'd0), .ml_w1(32'd0), .ml_w2(32'd0), .ml_w3(32'd0), .ml_cdi(16'd0), .ml_cdiv(4'd0), .ml_c(40'd0),
    .ml_cv(1'b0), .ml_sb0(32'd0), .ml_sb1(32'd0), .ml_sb2(32'd0), .ml_sb3(32'd0), .ml_sbv(1'b0), .ml_wv(1'b0),
    .tx_vs({4{vs}}), .tx_pe({4{pe}}), .mst_mtp(1'b0), .aux_tx(auxch_out), .aux_tx_oe(~auxch_tri), .aux_rx(aux_rx), .aux_rx_oe(aux_rx_oe), .hpd(hpd));

  // +DPV_DEBUG: the design's training / link state and the first characters of lane 0 after each change (the sink's own trace is +DP_TRACE)
  logic dbg = 1'b0;
  initial dbg = $test$plusargs("DPV_DEBUG");
  integer dbg_left = 0;
  always @(tx_clock_train or tx_align_train or tx_link_established or tx_powerup_channel) if (dbg) begin
    $display("DPV t=%0t clock_train=%b align_train=%b established=%b powerup=%b", $time, tx_clock_train, tx_align_train, tx_link_established, tx_powerup_channel);
    dbg_left = 24;
  end
  always @(posedge lclk) if (dbg && dbg_left > 0) begin
    $display("DPV t=%0t lane0 sym k=%b d=%h lane1 k=%b d=%h", $time, ml_k[0], ml_d[7:0], ml_k[1], ml_d[15:8]);
    dbg_left = dbg_left - 1;
  end

  // +DPV_WIN_FROM=<us> +DPV_WIN_TO=<us>: every character pair of both lanes in that window
  longint win_from = -1, win_to = -1;
  initial begin
    if ($value$plusargs("DPV_WIN_FROM=%d", win_from)) win_from = win_from * 1000000;
    if ($value$plusargs("DPV_WIN_TO=%d", win_to)) win_to = win_to * 1000000;
  end
  always @(posedge lclk) if (win_from >= 0 && $time >= win_from && $time <= win_to)
    $display("DPVW t=%0t l0 %b %h l1 %b %h", $time, ml_k[0], ml_d[7:0], ml_k[1], ml_d[15:8]);

  initial begin
    #(WATCH_MS * 64'd1000000000);
    $display("DP E2E FAIL: watchdog (%0d ms) established=%b powerup=%b", WATCH_MS, tx_link_established, tx_powerup_channel);
    $finish;
  end
endmodule
