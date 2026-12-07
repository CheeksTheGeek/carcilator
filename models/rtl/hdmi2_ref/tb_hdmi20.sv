// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-HDMI20 testbench: a 2.0 Source (the 1.4 character source hdmi_src, the scrambler hdmi_scr, the DDC E-EDID reader and the SCDC master) <-> the Carcilator foreign modules of
// crates/hdmi2-carc: the sink's DDC pins with the HF-VSDB, SCDC target and Read Request driver (hdmi2_ddc_sink) and the link receiver (hdmi2_link_sink: descrambler, the 1.4 and 2.0
// rule checkers, frames; it ends the run). Sequence: +5 V -> Hot Plug Detect -> E-EDID read -> SCDC: Source_Version, [RR_Enable], TMDS_Configuration (the TMDS clock is stopped around
// the write when the ratio is 1/40, 6.1.3.2) -> TMDS clock (TMDS_PS per character; the clock pin runs at 1/4 of it with RATIO40) -> scrambled video -> update flags polled or read after
// a Read Request, TMDS_Scrambler_Status read -> the sink ends the run after FRAMES frames once the master is done.
//
//   +SEED=n   moves the start of the SCDC traffic, the polling interval and the clock-off time inside their legal ranges (a sweep changes the whole timing of the run)
//   +FAULT=n  source fault: 1 HDMI2-R1 .. see rtl/hdmi2_ref/scdc_master.sv (1, 2, 3, 11 .. 18) and rtl/hdmi2_ref/hdmi_scr.sv (4 .. 10)
//   +SRC_FAULT=n  a fault of the 1.4 character source (hdmi_src), e.g. 41 / 40 for the 4:2:0 rules Y5 / Y3
//   +INTERLACED=1  the sink's checker is told the configured format is interlaced (HDMI2-Y6; the source RTL has no interlaced raster: this run only exercises the rule end to end)
//   +SINK_BUG=n, +RR_FAULT=n   the sink (hdmi2_ddc_sink)
`timescale 1ps/1ps

module tb;
  parameter int SCR = 1;              // scramble (Scrambling_Enable written 1)
  parameter int RATIO40 = 0;          // TMDS_Bit_Clock_Ratio 1/40 (character rate above 340 Mcsc)
  parameter int RR = 0;               // Read Request instead of polling
  parameter int RRCAP = 0;            // the sink's RR_Capable
  parameter int HF = 1;               // the E-EDID has an HF-VSDB
  parameter int SCDC = 1;             // its SCDC_Present
  parameter int MAXRATE = 0;          // Max_TMDS_Character_Rate (5 MHz units)
  parameter int TMDS_PS = 5000;       // character period in ps (200 Mcsc); 2900 = 344.8 Mcsc
  parameter int CSP = 0;              // the source's pixel encoding (hdmi_src CSP: 3 = YCbCr 4:2:0)
  parameter int DEPTH = 24;           // bits per mapped pixel (24, 30, 36, 48)
  parameter int PR = 0;               // pixel repetition (hdmi_src PR: every pixel is sent PR + 1 times and the AVI InfoFrame says so)
  parameter int Y420 = 0;             // the foreign sink judges the stream as 4:2:0 (Cfg20.sends_420)
  parameter int DC420 = 2;            // the sink's HF-VSDB DC_30bit_420 / DC_36bit_420 (2: declared with MAXRATE)
  parameter int FRAMES = 40;
  parameter int NPOLL = 3;
  parameter longint WATCH_US = 400000;

  logic clk = 1'b0;                   // 10 MHz system clock (DDC / SCDC, the wake clock of the foreign DDC model)
  always #50000 clk = ~clk;
  logic rst_n = 1'b0;
  initial #1000000 rst_n = 1'b1;

  logic [7:0] fault, src_fault;
  integer fv, seed;
  initial begin
    fault = 8'd0; src_fault = 8'd0; seed = 0;
    if ($value$plusargs("SRC_FAULT=%d", fv)) src_fault = fv[7:0];     // a hdmi_src fault (rtl/hdmi_ref/hdmi_src.sv: 41 GCP CD, 40 AVI Y for 4:2:0)
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    if ($value$plusargs("SEED=%d", seed)) ;
  end
  // seed-dependent timing, all inside the legal ranges
  logic [15:0] poll_us, gap_us, start_us;
  initial begin
    poll_us = 16'd200 + 16'((seed * 37) % 300);
    gap_us = 16'd2000 + 16'((seed * 1531) % 40000);       // 2 ms .. 42 ms (limits 1 ms and 100 ms)
    start_us = 16'((seed * 53) % 400);
  end

  // ---- DDC
  wire r_scl_lo, r_sda_lo, m_scl_lo, m_sda_lo, s_scl_lo, s_sda_lo;
  wire scl = ~(r_scl_lo | m_scl_lo | s_scl_lo);
  wire sda = ~(r_sda_lo | m_sda_lo | s_sda_lo);
  wire hpd, p5v, rd_done, rd_fail, rd_hdmi, rd_ai, sums_ok;
  wire [15:0] phys;
  wire [2:0] nblk;
  wire [7:0] rd_reads;
  wire [31:0] ddc_viol;
  logic tmds_pin;
  ddc_edid_reader #(.CYC_PER_US(10)) rd (
    .clk(clk), .rst_n(rst_n), .scl_i(scl), .sda_i(sda), .hpd(hpd), .scl_lo(r_scl_lo), .sda_lo(r_sda_lo), .p5v(p5v),
    .done(rd_done), .fail(rd_fail), .hdmi(rd_hdmi), .ai(rd_ai), .phys(phys), .nblk(nblk), .sums_ok(sums_ok), .reads(rd_reads));

  hdmi2_ddc_sink #(.HF(HF), .SCDC(SCDC), .RRCAP(RRCAP), .MAXRATE(MAXRATE), .TMDS_PS(TMDS_PS), .DEPTH(DEPTH), .Y420(Y420), .DC420(DC420), .WAKE_PS(100000)) ddc (
    .wake(clk), .scl(scl), .sda(sda), .p5v(p5v), .tmds_pin(tmds_pin), .scl_lo(s_scl_lo), .sda_lo(s_sda_lo), .hpd(hpd), .viol(ddc_viol));

  // ---- the SCDC master
  wire tmds_run, scr_en, m_done, cfg_done;
  wire [31:0] n_tx, n_rr;
  logic go = 1'b0;
  always @(posedge clk) if (rd_done === 1'b1 && !go) begin
    go <= 1'b1;
    $display("HDMI TB: E-EDID read done: blocks=%0d hdmi=%0d phys=%h sums_ok=%0d", nblk, rd_hdmi, phys, sums_ok);
  end
  scdc_master #(.CYC_PER_US(10), .SCR(SCR), .RATIO40(RATIO40), .RR(RR), .NPOLL(NPOLL), .SCDC(SCDC)) mst (
    .clk(clk), .rst_n(rst_n), .go(go), .poll_us(poll_us), .gap_us(gap_us), .start_us(start_us), .fault(fault), .scl_i(scl), .sda_i(sda), .scl_lo(m_scl_lo), .sda_lo(m_sda_lo),
    .tmds_run(tmds_run), .scr_en(scr_en), .done(m_done), .cfg_done(cfg_done), .n_tx(n_tx), .n_rr(n_rr));

  // ---- TMDS: the character clock runs while the master allows it; the clock pin is the character clock or a quarter of it (ratio 1/40)
  logic char_clk = 1'b0;
  always #(TMDS_PS / 2) if (tmds_run) char_clk = ~char_clk;
  logic [1:0] pcnt = 2'd0;
  always @(posedge char_clk) pcnt <= pcnt + 2'd1;
  assign tmds_pin = (RATIO40 != 0 && fault != 8'd2) ? pcnt[1] : char_clk;

  logic [5:0] rcnt = 6'd0;
  always @(posedge char_clk) if (rcnt < 6'd40) rcnt <= rcnt + 6'd1;
  wire src_rst_n = (rcnt >= 6'd40);

  wire [9:0] c0, c1, c2, o0, o1, o2;
  wire [31:0] sscps;
  wire scrambling;
  hdmi_src #(.TMDS_HZ(1000000000000 / TMDS_PS), .FS(0), .CSP(CSP), .DEPTH(DEPTH), .PR(PR)) src (.clk(char_clk), .rst_n(src_rst_n), .hdmi_en(1'b1), .ai_en(1'b0), .fault(src_fault), .ch0(c0), .ch1(c1), .ch2(c2));
  hdmi_scr scr (.clk(char_clk), .rst_n(src_rst_n), .en(scr_en), .fault(fault), .i0(c0), .i1(c1), .i2(c2), .o0(o0), .o1(o1), .o2(o2), .sscps(sscps), .scrambling(scrambling));

  // the run of an R4 fault (scrambling enabled in the sink, the source never scrambles) is ended 120 ms after the write by this timer
  logic force_done = 1'b0;
  initial begin
    wait (cfg_done === 1'b1);
    if (fault == 8'd3) begin
      #120000000000;
      force_done = 1'b1;
    end else if (fault == 8'd6 || fault == 8'd1) begin
      #8000000000;
      force_done = 1'b1;
    end else if (fault == 8'd19) begin
      #25000000000;
      force_done = 1'b1;
    end
  end
  wire [31:0] viol, frames;
  hdmi2_link_sink #(.HF(HF), .SCDC(SCDC), .RRCAP(RRCAP), .MAXRATE(MAXRATE), .TMDS_PS(TMDS_PS), .DEPTH(DEPTH), .PR(PR), .Y420(Y420), .DC420(DC420), .SCR(SCR), .RATIO40(RATIO40), .FRAMES(FRAMES)) lnk (
    .char_clk(char_clk), .ch0(o0), .ch1(o1), .ch2(o2), .done_in(m_done | force_done), .viol(viol), .frames(frames));

  initial begin
    #(WATCH_US * 1000000);
    $display("HDMI E2E FAIL: watchdog (%0d us) frames=%0d viol=%0d master_done=%b", WATCH_US, frames, viol, m_done);
    $finish;
  end
endmodule
