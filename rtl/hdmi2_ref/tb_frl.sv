// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-FRL testbench: the FRL source (frl_src.sv: link training over a byte register bus, link training patterns, packets, Super Blocks with Reed-Solomon parity, lanes, scrambling,
// 16b18b) <-> the Carcilator foreign module hdmi_frl_sink (crates/hdmi2-carc/src/frl.rs: SCDC target + sink machine, FRL receiver, rule checker; it ends the run).
// The clock is the FRL character clock (TCLK_PS), the lanes are parallel 18 bit words. Time scale: CPM clock cycles are one specification millisecond (SCALE = 1 ms / (CPM * TCLK_PS)).
//
//   +SEED=n   changes the start delay, the gaps and packet cuts, the PRNG of the video stream, the seeded error positions
//   +FAULT=n  source fault (frl_src.sv): the rule it breaks (ids of docs/ref/hdmi/rules2.md)
//        1 F4 reserved Map Type             2 F5 Gap Map Length 2             3 F6 Active Video packet of length 1   4 F7 packet over the end of the Super Block
//        5 F8 wrong guard band byte         6 F11 reserved blanking bit       7 F12 repeat count not maximal         8 F3 SR too early
//        9 F1 marker missing on one lane   10 F2 stray SSB                   11 R1 uncorrectable RS block
//       12 T1 FRL_Rate before FLT_ready    13 T2 FRL_Rate 7                  14 T4 poll every 3 ms                   15 T5 FLT_update cleared after 12 ms
//       16 T11 LTP requests ignored        17 T9 TxFFE requests ignored      18 T13 video before FRL_start           19 T8 same rate after a rate change request
//       20 T3 the FLT timer ignored (with +SINK_ENDLESS)                     21 T12 a wrong LTP character          22 F9 short first line     23 F10 padding too long
//       40 correctable symbol errors (corrected, counted, no violation)      41 a character bit error per 5 Super Blocks (character error detection)
//   +SINK_FAULT=n  a defect of the sink side (hdmi_frl_sink): 1 T6 answers late, 2 T7 FRL_start late, 3 L2 lock bits never set, 4 R2 corrections not counted, 5 R3 RS_C_Valid never set, 6 L4 errors not counted
`timescale 1ps/1ps

module tb;
  parameter int LANES = 4;
  parameter int RATE0 = 6;            // the FRL_Rate the source starts with
  parameter int TCLK_PS = 2000;       // character period (the same for every FRL_Rate: defined here)
  parameter int CPM = 500;            // clock cycles per (scaled) specification millisecond: 500 * 2000 ps = 1 us
  parameter int SCALE = 1000;         // 1 ms / (CPM * TCLK_PS) = 1e9 ps / 1e6 ps (the checker divides its limits by it)
  parameter int HACT = 12;
  parameter int NLINES = 4;
  parameter int VIDEO_SBS = 20;
  parameter int MIN_LINES = 6;
  parameter int SINK_PASS_MAX = 6;
  parameter int SINK_FFE = 0;
  parameter int SINK_ENDLESS = 0;
  parameter int ACC_CYC = 12;
  parameter longint RUN_CYC = 130000;

  logic clk = 1'b0;
  always #(TCLK_PS / 2) clk = ~clk;
  logic rst_n = 1'b0;
  initial #(20 * TCLK_PS) rst_n = 1'b1;

  logic [31:0] seed;
  logic [7:0] fault;
  integer fv;
  initial begin
    seed = 32'd1; fault = 8'd0;
    if ($value$plusargs("SEED=%d", fv)) seed = fv;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire scdc_req, scdc_we, scdc_ack;
  wire [7:0] scdc_addr, scdc_wdata, scdc_rdata;
  wire [71:0] chars;
  wire tx_valid, done;
  wire [15:0] ltp;
  wire [7:0] ffe;
  wire [2:0] phase, rate;
  wire [15:0] sbs;
  wire [31:0] viol;

  frl_src #(.LANES(LANES), .RATE0(RATE0), .CPM(CPM), .HACT(HACT), .NLINES(NLINES), .VIDEO_SBS(VIDEO_SBS), .ACC_CYC(ACC_CYC), .RUN_CYC(RUN_CYC)) src (
    .clk(clk), .rst_n(rst_n), .seed(seed), .fault(fault),
    .scdc_req(scdc_req), .scdc_we(scdc_we), .scdc_addr(scdc_addr), .scdc_wdata(scdc_wdata), .scdc_ack(scdc_ack), .scdc_rdata(scdc_rdata),
    .chars(chars), .tx_valid(tx_valid), .ltp_o(ltp), .ffe_o(ffe), .phase_o(phase), .rate_o(rate), .done(done), .sbs_o(sbs));

  hdmi_frl_sink #(.LANES(LANES), .TCLK_PS(TCLK_PS), .SCALE(SCALE), .HACT(HACT), .NLINES(NLINES), .ACC_CYC(ACC_CYC), .SINK_PASS_MAX(SINK_PASS_MAX), .SINK_FFE(SINK_FFE),
                 .SINK_ENDLESS(SINK_ENDLESS), .MIN_LINES(MIN_LINES)) snk (
    .clk(clk), .rst_n(rst_n), .ch0(chars[17:0]), .ch1(chars[35:18]), .ch2(chars[53:36]), .ch3(chars[71:54]), .tx_valid(tx_valid), .ltp(ltp), .ffe(ffe), .phase(phase), .rate(rate), .done(done),
    .req(scdc_req), .we(scdc_we), .addr(scdc_addr), .wdata(scdc_wdata), .ack(scdc_ack), .rdata(scdc_rdata), .viol(viol));

  // backstop: the foreign module ends the run when the source says done (the source has a run budget); this only catches a dead testbench
  initial begin
    #(RUN_CYC * TCLK_PS * 2);
    $display("FRL E2E watchdog: no result");
    $finish;
  end
endmodule
