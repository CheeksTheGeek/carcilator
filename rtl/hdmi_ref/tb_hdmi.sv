// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-HDMI testbench: the RTL source (hdmi_src.sv) and the RTL DDC reader (ddc_edid_reader.sv) <-> the Carcilator foreign modules of crates/hdmi-carc: the sink's DDC pins and Hot
// Plug Detect (hdmi_ddc_sink: an E-DDC target with the E-EDID, the DDC / HPD / I2C checkers) and the link receiver (hdmi_link_sink: the link rule checker, bit-exact frame and audio
// comparison; it ends the run). Sequence: +5 V -> Hot Plug Detect -> the source reads the E-EDID (segment pointer for the blocks above 255) -> it starts the TMDS clock and sends DVI
// or HDMI (guard bands, data islands) as the E-EDID says (an HDMI Vendor-Specific Data Block) -> the sink checks FRAMES frames.
//
//   +FAULT=n  source fault (hdmi_src.sv), the rule it breaks (ids of docs/ref/hdmi/rules.md):
//        1 HDMI-B1  header parity of audio packets       2 HDMI-B2  subpacket parity       3 HDMI-K3  InfoFrame checksum (an SPD InfoFrame)   4 HDMI-K5  AVI length 12
//        5 HDMI-A1  audio parity bit                     6 HDMI-A2  N out of range         7 HDMI-A3  CTS off by 100                          8 HDMI-A5  channel status fs code
//        9 HDMI-K8  ACR HB1 != 0                        10 HDMI-K1  Null packet != 0      12 HDMI-K6  Audio InfoFrame version 2             13 HDMI-F1  no AVI InfoFrame
//       14 HDMI-F2  no Audio InfoFrame                  15 HDMI-V1  AVI says PR = 1       16 HDMI-C1  a stray character                     17 HDMI-P1  control period 10 characters
//       18 HDMI-P2  7 preamble characters               19 HDMI-G3  one trailing guard    20 HDMI-G1  one video guard (+HDMI_MODE=0)         21 HDMI-M1 HDMI-M2  HDMI stream to a DVI sink
//       22 HDMI-K11 Gamut Metadata Packet_Seq 0 (profile P0)   23 HDMI-D2  GCP with the undefined CD = 3   24 HDMI-D3 HDMI-D4  GCP with PP = 2 although Default_Phase promises the last phase
//       25 HDMI-K12 MPEG InfoFrame version 2      26 HDMI-K13 ACP_Type 5        27 HDMI-K14 ISRC_Status 011        28 HDMI-K15 ISRC_Cont without an ISRC2 packet
//       29 HDMI-M4  ACP / ISRC to a sink without Supports_AI      30 HDMI-M1 HDMI-M2  source keeps the HDMI mode after the E-EDID changed to DVI (CHANGE_KIND)
//   +DDC_FAULT=nack (the sink does not answer on the DDC: HDMI-H3), +HPD_FAULT=5v (HDMI-H1), +HPD_FAULT=pulse (HDMI-H2, with CHANGE_AT_US), +EDID_FAULT=n (the E-EDID of the sink, hdmi_ddc_sink), +HDMI_MODE=n (checker mode), +HDMI_QUIET
// Output: "HDMI E2E PASS [...]" / "HDMI E2E FAIL [...]" and "HDMI RULES [...] ids" (printed by the link sink, which ends the run), or a watchdog failure.
`timescale 1ps/1ps

module tb;
  parameter int KIND = 0;           // sink: 0 HDMI sink (one CEA extension), 1 DVI sink (no extension), 2 HDMI sink with two more extension blocks (segment pointer)
  parameter int MODE = 1;           // link checker: 1 HDMI sink, 2 DVI sink, 0 unknown
  parameter int FS = 48000;         // audio sample rate (0: none; 0 with a DVI sink)
  parameter int PR = 0;
  parameter int VIC = 0;
  parameter int GCP = 0;
  parameter int DC = 0;
  parameter int DEPTH = 24;         // colour depth in bits per pixel: 24, 30, 36, 48 (deep colour: GCP with CD, pixel groups of 4 / 2 / 1 pixels in 5 / 3 / 2 characters)
  parameter int CSP = 0;            // colour space: 0 RGB, 1 YCbCr 4:4:4, 2 YCbCr 4:2:2 (24 bit packing)
  parameter int VSI = 0;            // Vendor Specific InfoFrame: 0 none, 1 HDMI_VIC (VSI_ARG), 2 3D structure (VSI_ARG, 3D_Ext_Data VSI_EXT), 3 HDMI_Video_Format 0
  parameter int VSI_ARG = 0;
  parameter int VSI_EXT = 0;
  parameter int GAMUT = 0;          // 1: a Gamut Metadata packet per frame
  parameter int SPD = 0;            // 1: a Source Product Descriptor InfoFrame per frame
  parameter int MPEG = 0;           // 1: an MPEG Source InfoFrame per frame
  parameter int ACP = 0;            // 1: an ACP packet per frame (only to a sink with Supports_AI)
  parameter int ISRC = 0;           // 1: an ISRC1 + ISRC2 pair per frame (only to a sink with Supports_AI)
  parameter int AI = 0;             // the sink's HDMI VSDB has Supports_AI
  parameter int CHANGE_KIND = -1;   // >= 0: after the Hot Plug Detect pulse the sink's E-EDID is of this KIND (0 HDMI, 1 DVI); the source restarts in the new mode (epoch 1)
  parameter int FRAMES = 12;
  parameter int HACT = 32, HFP = 16, HSW = 16, HBP = 48, VACT = 8, VFP = 2, VSW = 2, VBP = 4;
  parameter longint TMDS_HZ = 25000000;
  parameter int NOM_N = 6144;
  parameter int PIXELS = 1;
  parameter longint WATCH_US = 400000;
  parameter int EXPECT_REREAD = 0;      // 1: at REREAD_CHECK_US the source must have read the E-EDID a second time (physical address 2.0.0.0)
  parameter longint REREAD_CHECK_US = 200000;
  parameter int CHANGE_AT_US = 0;      // the sink changes its E-EDID at this time and signals it with a Hot Plug Detect low pulse (HDMI-H2 judges its length); 0: never

  // system clock 10 MHz (DDC reader, the wake clock of the foreign DDC model), TMDS clock 25 MHz, started once the E-EDID is read
  logic clk = 1'b0;
  always #50000 clk = ~clk;
  logic rst_n = 1'b0;
  initial #1000000 rst_n = 1'b1;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  // ---- DDC
  wire m_scl_lo, m_sda_lo, s_scl_lo, s_sda_lo;
  wire scl = ~(m_scl_lo | s_scl_lo);
  wire sda = ~(m_sda_lo | s_sda_lo);
  wire hpd, p5v, rd_done, rd_fail, rd_hdmi, rd_ai, sums_ok;
  wire [15:0] phys;
  wire [2:0] nblk;
  wire [31:0] ddc_viol;

  wire [7:0] rd_reads;
  ddc_edid_reader #(.CYC_PER_US(10)) rd (
    .clk(clk), .rst_n(rst_n), .scl_i(scl), .sda_i(sda), .hpd(hpd), .scl_lo(m_scl_lo), .sda_lo(m_sda_lo), .p5v(p5v),
    .done(rd_done), .fail(rd_fail), .hdmi(rd_hdmi), .ai(rd_ai), .phys(phys), .nblk(nblk), .sums_ok(sums_ok), .reads(rd_reads));

  // the E-EDID is read again after a Hot Plug Detect low pulse (the sink changes its source physical address 1.0.0.0 -> 2.0.0.0 at CHANGE_AT_US, hdmi_ddc_sink)
  logic [7:0] reads_q = 8'd0;
  always @(posedge clk) if (rd_reads !== reads_q) begin
    reads_q <= rd_reads;
    $display("HDMI TB: E-EDID read #%0d done: phys=%h hdmi=%0d blocks=%0d sums_ok=%0d", rd_reads, phys, rd_hdmi, nblk, sums_ok);
  end
  if (EXPECT_REREAD != 0) begin : g_reread
    initial begin
      #(REREAD_CHECK_US * 1000000);
      if (rd_reads >= 8'd2 && phys === 16'h2000 && rd_hdmi === 1'b1 && sums_ok === 1'b1)
        $display("HDMI TB: E-EDID re-read verified: reads=%0d phys=%h", rd_reads, phys);
      else begin
        $display("HDMI E2E FAIL: E-EDID not re-read after the Hot Plug Detect pulse (reads=%0d phys=%h hdmi=%b sums_ok=%b)", rd_reads, phys, rd_hdmi, sums_ok);
        $finish;
      end
    end
  end

  hdmi_ddc_sink #(.KIND(KIND), .PHYS(16'h1000), .DC(DC), .AI(AI), .CHANGE_KIND(CHANGE_KIND), .CHANGE_AT_PS(64'(CHANGE_AT_US) * 64'd1000000), .WAKE_PS(100000)) ddc (
    .wake(clk), .scl(scl), .sda(sda), .p5v(p5v), .scl_lo(s_scl_lo), .sda_lo(s_sda_lo), .hpd(hpd), .viol(ddc_viol));

  // ---- TMDS
  logic go = 1'b0;
  logic tmds_clk = 1'b0;
  logic hdmi_en = 1'b0;
  logic ai_en = 1'b0;
  logic [3:0] epoch = 4'd0;
  logic [3:0] restart = 4'd0;
  logic rst_src = 1'b0;
  // a changed E-EDID of another kind (CHANGE_KIND): when the second read ends the source is held in reset for 8 system clocks (epoch bit 3: the link sink pauses), then
  // restarted in the new mode (epoch 1: the link sink starts a new checker and sink in the mode of the new E-EDID)
  always @(posedge clk) begin
    if (rd_done === 1'b1 && !go && restart == 4'd0 && epoch == 4'd0) begin
      go <= 1'b1;
      hdmi_en <= rd_hdmi || (fault == 8'd21);
      ai_en <= rd_ai;
      $display("HDMI TB: E-EDID read done: blocks=%0d hdmi=%0d phys=%h sums_ok=%0d ack_fail=%0d -> %s", nblk, rd_hdmi, phys, sums_ok, rd_fail,
               (rd_hdmi || fault == 8'd21) ? "HDMI" : "DVI");
    end else if (CHANGE_KIND >= 0 && go && epoch == 4'd0 && rd_reads >= 8'd2 && rd_done === 1'b1 && restart == 4'd0) begin
      restart <= 4'd1;
      rst_src <= 1'b1;
      epoch <= 4'd8;
      hdmi_en <= (fault == 8'd30) ? hdmi_en : rd_hdmi;       // fault 30: the source ignores the re-read E-EDID and keeps its mode (HDMI-M1, HDMI-M2 towards a DVI sink)
      ai_en <= rd_ai;
      $display("HDMI TB: E-EDID changed kind: hdmi=%0d -> restart the source", rd_hdmi);
    end else if (restart != 4'd0 && restart < 4'd9) begin
      restart <= restart + 4'd1;
      if (restart == 4'd8) begin
        epoch <= 4'd1;
        rst_src <= 1'b0;
      end
    end
  end
  always #20000 if (go) tmds_clk = ~tmds_clk;

  logic [5:0] rcnt = 6'd0;
  always @(posedge tmds_clk) if (rst_src) rcnt <= 6'd0; else if (rcnt < 6'd40) rcnt <= rcnt + 6'd1;
  wire src_rst_n = (rcnt >= 6'd40) && !rst_src;

  wire [9:0] ch0, ch1, ch2;
  hdmi_src #(.HACT(HACT), .HFP(HFP), .HSW(HSW), .HBP(HBP), .VACT(VACT), .VFP(VFP), .VSW(VSW), .VBP(VBP), .PR(PR), .VIC(VIC), .FS(FS), .TMDS_HZ(TMDS_HZ), .NOM_N(NOM_N), .GCP(GCP),
                .DEPTH(DEPTH), .CSP(CSP), .VSI(VSI), .VSI_ARG(VSI_ARG), .VSI_EXT(VSI_EXT), .GAMUT(GAMUT), .SPD(SPD), .MPEG(MPEG), .ACP(ACP), .ISRC(ISRC)) src (
    .clk(tmds_clk), .rst_n(src_rst_n), .hdmi_en(hdmi_en), .ai_en(ai_en), .fault(fault), .ch0(ch0), .ch1(ch1), .ch2(ch2));

  wire [31:0] viol, frames;
  wire hdmi_mode;
  hdmi_link_sink #(.MODE(MODE), .HACT(HACT), .HFP(HFP), .HSW(HSW), .HBP(HBP), .VACT(VACT), .VFP(VFP), .VSW(VSW), .VBP(VBP), .PR(PR), .FRAMES(FRAMES), .TMDS_HZ(TMDS_HZ),
                   .FS(FS), .NOM_N(NOM_N), .AVI_REQ(KIND == 1 ? 0 : 1), .EXPECT_VIC((KIND == 1 && CHANGE_KIND < 0) ? -1 : VIC), .AI(AI), .MPEG(MPEG), .ACP(ACP), .ISRC(ISRC), .SWITCH(CHANGE_KIND < 0 ? 0 : (CHANGE_KIND == 1 ? 1 : 2)), .PIXELS(PIXELS), .MIN_AUDIO(FS == 0 ? 0 : 8),
                   .DEPTH(DEPTH), .CSP(CSP), .VSI(VSI), .VSI_ARG(VSI_ARG), .VSI_EXT(VSI_EXT), .GAMUT(GAMUT), .SPD(SPD)) lnk (
    .tmds_clk(tmds_clk), .epoch(epoch), .ch0(ch0), .ch1(ch1), .ch2(ch2), .viol(viol), .frames(frames), .hdmi_mode(hdmi_mode), .tmds_khz());

  initial begin
    #(WATCH_US * 1000000);
    $display("HDMI E2E FAIL: watchdog (%0d us) go=%b frames=%0d viol=%0d", WATCH_US, go, frames, viol);
    $finish;
  end
endmodule
