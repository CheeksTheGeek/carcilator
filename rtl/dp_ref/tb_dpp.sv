// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-DP++ testbench (README section 37): a dual-mode DisplayPort source in DVI / HDMI mode drives a real TMDS stream through a cable adaptor into the HDMI sink model.
//   dp_dm (role 0, the dual-mode source: CA_DET, the ID, the EDID, the adaptor type and maximum TMDS clock over the DDC, the decision to start the TMDS output) <-> dm_port (the cable adaptor
//   on the DDC pins, the DP++ checker DP-E1 .. DP-E8)
//   hdmi_src (the HDMI 1.4 / DVI 1.0 transmitter of rtl/hdmi_ref, started by the source's TMDS enable) -> the adaptor's TMDS channels (lane 0 channel 2, lane 1 channel 1, lane 2 channel 0, lane 3 the
//   clock, DPIG 5.1.1) -> hdmi_link_sink (the HDMI sink: frames, InfoFrames, audio, the rule checker HDMI-*; it measures the TMDS clock and ends the run)
//
//   +DP_ADAPTOR=n   0 none, 1 HDMI cable adaptor, 2 DVI cable adaptor     +DP_ADAPTYPE=2|3 [+DP_MAXCLK=n]  a type 2 adaptor / an LSPCON reporting n x 2.5 MHz     +DP_ADAID=n  any REG_ADAPTOR_ID (decimal)     +FAULT=n  source fault (dp_dm.sv; 15: the limit is ignored, 16 / 17: TMDS_OEN)
//   +HFAULT=n       fault of the HDMI transmitter (hdmi_src, the numbers of tb_hdmi.sv)       +DP_ADFAULT=1  adaptor fault
// Build-time: TMDS_HZ (the TMDS clock; dp_dm wants TMDS_HZ / 1000 kHz), MODE / AVI_REQ / FS (the HDMI link checker; a DVI build is MODE=2 AVI_REQ=0 FS=0), the raster.
// Output: "DP E2E PASS|FAIL" and "DP RULES <ids>" (the dual-mode fixture), then "HDMI E2E PASS|FAIL" and "HDMI RULES <ids>" (the link sink, which ends the run); a source that refuses the
// stream (the adaptor cannot pass the clock) ends the run itself (no HDMI lines).
`timescale 1ps/1ps

module tb;
  parameter int MODE = 1;           // HDMI link checker: 1 HDMI sink, 2 DVI sink
  parameter int AVI_REQ = 1;
  parameter int FS = 48000;
  parameter int NOM_N = 6144;
  parameter int PIXELS = 1;
  parameter int FRAMES = 12;
  parameter int HACT = 32, HFP = 16, HSW = 16, HBP = 48, VACT = 8, VFP = 2, VSW = 2, VBP = 4;
  parameter longint TMDS_HZ = 25200000;
  parameter longint WATCH_US = 120000;

  logic clk = 1'b0;
  always #250000 clk = ~clk;         // 0.5 us

  logic [7:0] fault, hfault;
  integer fv, hv;
  initial begin
    fault = 8'd0; hfault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    if ($value$plusargs("HFAULT=%d", hv)) hfault = hv[7:0];
  end

  wire [15:0] ca_det_mv, pwr_mv, pull_mv, term_mv;
  wire [7:0] cap_pf, lane_map;
  wire [3:0] aux_map;
  wire [1:0] mode;
  wire scl_i, sda_i, pin13, pin14, scl_lo, sda_lo, ddc_en, aux_en, mode_v, hpd, pwr_en, pwr_v, done, aux_i, aux_ie, auxs_o, auxs_oe, tmds_en, tmds_ref;
  wire [31:0] tmds_khz;

  dm_port #(.ROLE(0), .ADAPTOR(1)) port (
    .clk(clk), .scl_lo(scl_lo), .sda_lo(sda_lo), .ddc_en(ddc_en), .aux_en(aux_en), .mode(mode), .mode_v(mode_v), .pwr_mv(pwr_mv), .pull_mv(pull_mv), .term_mv(term_mv),
    .cap_pf(cap_pf), .lane_map(lane_map), .aux_map(aux_map), .hpd(hpd), .pwr_en(pwr_en), .pwr_v(pwr_v), .done(done), .auxs_o(auxs_o), .auxs_oe(auxs_oe), .tmds_en(tmds_en), .tmds_ref(tmds_ref),
    .tmds_khz(tmds_khz), .aux_i(aux_i), .aux_ie(aux_ie), .ca_det_mv(ca_det_mv), .scl_i(scl_i), .sda_i(sda_i), .pin13(pin13), .pin14(pin14));

  dp_dm #(.TMDS_KHZ(TMDS_HZ / 1000)) dut (
    .clk(clk), .role(2'd0), .fault(fault), .ca_det_mv(ca_det_mv), .scl_i(scl_i), .sda_i(sda_i), .pin13(pin13), .pin14(pin14), .aux_i(aux_i), .aux_ie(aux_ie), .scl_lo(scl_lo), .sda_lo(sda_lo),
    .ddc_en(ddc_en), .aux_en(aux_en), .mode(mode), .mode_v(mode_v), .pwr_mv(pwr_mv), .pull_mv(pull_mv), .term_mv(term_mv), .cap_pf(cap_pf), .lane_map(lane_map), .aux_map(aux_map),
    .hpd(hpd), .pwr_en(pwr_en), .pwr_v(pwr_v), .auxs_o(auxs_o), .auxs_oe(auxs_oe), .tmds_en(tmds_en), .tmds_ref(tmds_ref), .done(done));

  // ---- TMDS: started by the source's TMDS enable, in the mode the source decided (HDMI when it found an HDMI adaptor)
  localparam longint H64 = (64'd500000000000 + TMDS_HZ / 2) / TMDS_HZ;
  localparam integer HALF = H64;
  logic tmds_clk = 1'b0;
  logic hdmi_en = 1'b0;
  logic go = 1'b0;
  always @(posedge clk) if (tmds_en && !go) begin go <= 1'b1; hdmi_en <= (mode == 2'd3); end
  always #(HALF) if (go) tmds_clk = ~tmds_clk;

  logic [5:0] rcnt = 6'd0;
  always @(posedge tmds_clk) if (rcnt < 6'd40) rcnt <= rcnt + 6'd1;
  wire src_rst_n = (rcnt >= 6'd40);

  wire [9:0] ch0, ch1, ch2;
  hdmi_src #(.HACT(HACT), .HFP(HFP), .HSW(HSW), .HBP(HBP), .VACT(VACT), .VFP(VFP), .VSW(VSW), .VBP(VBP), .FS(FS), .TMDS_HZ(TMDS_HZ), .NOM_N(NOM_N)) src (
    .clk(tmds_clk), .rst_n(src_rst_n), .hdmi_en(hdmi_en), .ai_en(1'b0), .fault(hfault), .ch0(ch0), .ch1(ch1), .ch2(ch2));

  // at least half of the audio samples the run's length at the TMDS clock holds (the sample packets go with the TMDS clock: a 148.5 MHz run of 12 small frames lasts 145 us)
  localparam longint EXP_AUDIO = (64'(FS) * FRAMES * (HACT + HFP + HSW + HBP) * (VACT + VFP + VSW + VBP)) / TMDS_HZ;
  localparam int MIN_AUDIO = (FS == 0) ? 0 : ((EXP_AUDIO / 2 < 1) ? 1 : int'(EXP_AUDIO / 2));
  wire [31:0] viol, frames, meas_khz;
  wire hdmi_mode;
  hdmi_link_sink #(.MODE(MODE), .HACT(HACT), .HFP(HFP), .HSW(HSW), .HBP(HBP), .VACT(VACT), .VFP(VFP), .VSW(VSW), .VBP(VBP), .FRAMES(FRAMES), .TMDS_HZ(TMDS_HZ), .FS(FS), .NOM_N(NOM_N),
                   .AVI_REQ(AVI_REQ), .EXPECT_VIC(AVI_REQ == 0 ? -1 : 0), .PIXELS(PIXELS), .MIN_AUDIO(MIN_AUDIO)) lnk (
    .tmds_clk(tmds_clk), .epoch(4'd0), .ch0(ch0), .ch1(ch1), .ch2(ch2), .viol(viol), .frames(frames), .hdmi_mode(hdmi_mode), .tmds_khz(meas_khz));
  assign tmds_khz = meas_khz;

  initial begin
    #(WATCH_US * 1000000);
    $display("DP E2E FAIL: watchdog (%0d us) tmds_en=%b frames=%0d viol=%0d", WATCH_US, tmds_en, frames, viol);
    $finish;
  end
endmodule
