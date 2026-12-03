// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-DM testbench (README section 37): the reference DP++ dual-mode device (dp_dm.sv, source or sink) <-> the cable adaptor fixture and the DP++ rule checker (dm_port,
// a Carci foreign module of crates/dp-carc).
//   +DP_ROLE=n +DP_ADAPTOR=n   override ROLE / ADAPTOR at run time (one build serves every run)
//   +FAULT=n         device fault (header of dp_dm.sv)     +DP_ADFAULT=1  adaptor fault (a wrong ID byte of an HDMI adaptor, an ID in a DVI adaptor)
//   +DP_PIN13=1 +DP_PIN14=1   the pin 13 / pin 14 levels of a tethered cable (1 = H)
// Output: "DP E2E PASS" or "DP E2E FAIL ..." and "DP RULES <ids>" (printed by the foreign module, which then calls $finish); a watchdog failure if nothing ends the run.
`timescale 1ps/1ps

module tb;
  parameter integer ROLE    = 0;     // 0: dual-mode source, 1: dual-mode sink, 2: CONNECTED_OFF entry request of a sink
  parameter integer ADAPTOR = 1;     // 0: none, 1: HDMI cable adaptor, 2: DVI cable adaptor
  parameter longint WATCH_CYC = 5000000;   // 0.5 us clocks: 2.5 s (the CONNECTED_OFF run needs 1.02 s)

  logic clk = 1'b0;
  always #250000 clk = ~clk;         // 0.5 us: one Manchester half bit of the AUX_CH per clock

  logic [7:0] fault;
  logic [1:0] role;
  integer fv, rv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    role = ROLE[1:0];
    if ($value$plusargs("DP_ROLE=%d", rv)) role = rv[1:0];
  end

  wire [15:0] ca_det_mv, pwr_mv, pull_mv, term_mv;
  wire [7:0] cap_pf, lane_map;
  wire [3:0] aux_map;
  wire [1:0] mode;
  wire scl_i, sda_i, pin13, pin14, scl_lo, sda_lo, ddc_en, aux_en, mode_v, hpd, pwr_en, pwr_v, done, aux_i, aux_ie, auxs_o, auxs_oe, tmds_en, tmds_ref;

  dm_port #(.ROLE(ROLE), .ADAPTOR(ADAPTOR)) port (
    .clk(clk), .scl_lo(scl_lo), .sda_lo(sda_lo), .ddc_en(ddc_en), .aux_en(aux_en), .mode(mode), .mode_v(mode_v), .pwr_mv(pwr_mv), .pull_mv(pull_mv), .term_mv(term_mv),
    .cap_pf(cap_pf), .lane_map(lane_map), .aux_map(aux_map), .hpd(hpd), .pwr_en(pwr_en), .pwr_v(pwr_v), .done(done), .auxs_o(auxs_o), .auxs_oe(auxs_oe), .tmds_en(tmds_en), .tmds_ref(tmds_ref), .tmds_khz(32'd0), .aux_i(aux_i), .aux_ie(aux_ie),
    .ca_det_mv(ca_det_mv), .scl_i(scl_i), .sda_i(sda_i), .pin13(pin13), .pin14(pin14));

  dp_dm #(.TMDS_KHZ(0)) dut (
    .clk(clk), .role(role), .fault(fault), .ca_det_mv(ca_det_mv), .scl_i(scl_i), .sda_i(sda_i), .pin13(pin13), .pin14(pin14), .aux_i(aux_i), .aux_ie(aux_ie), .scl_lo(scl_lo), .sda_lo(sda_lo), .ddc_en(ddc_en), .aux_en(aux_en),
    .mode(mode), .mode_v(mode_v), .pwr_mv(pwr_mv), .pull_mv(pull_mv), .term_mv(term_mv), .cap_pf(cap_pf), .lane_map(lane_map), .aux_map(aux_map), .hpd(hpd), .pwr_en(pwr_en),
    .pwr_v(pwr_v), .auxs_o(auxs_o), .auxs_oe(auxs_oe), .tmds_en(tmds_en), .tmds_ref(tmds_ref), .done(done));

  longint cycles = 0;
  always @(posedge clk) begin
    cycles <= cycles + 1;
    if (cycles == WATCH_CYC) begin
      $display("DP E2E FAIL: watchdog (%0d cycles) without the run ending", WATCH_CYC);
      $finish;
    end
  end
endmodule
