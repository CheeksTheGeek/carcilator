// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-SDX testbench, SD Express sideband: host (power, REFCLK, PERST#) <-> card (CLKREQ#, SD pins) + sideband rule monitor.
// +SDX_FAULT=<clkreq_late|refclk_short|sdclk_in_pcie|card_drives|none>. Output: "SDX E2E PASS" or "SDX E2E FAIL ...".
`timescale 1ps/1ps

module tb;
  logic wake = 1'b0;
  always #500000 wake = ~wake;

  wire vdd23, perst_n, refclk_ok, sd_clk, done, fail, clkreq_n, card_drive;
  wire [31:0] viol;

  sdx_sx_host #(.WAKE_PS(1000000)) host (.wake(wake), .clkreq_n(clkreq_n), .vdd23(vdd23), .perst_n(perst_n), .refclk_ok(refclk_ok),
      .sd_clk(sd_clk), .done(done), .fail(fail));
  sdx_sx_card #(.WAKE_PS(1000000)) card (.wake(wake), .vdd23(vdd23), .perst_n(perst_n), .clkreq_n(clkreq_n), .card_drive(card_drive));
  sdx_sx_mon #(.WAKE_PS(1000000)) mon (.wake(wake), .vdd23(vdd23), .perst_n(perst_n), .clkreq_n(clkreq_n), .refclk_ok(refclk_ok),
      .sd_clk(sd_clk), .card_drive(card_drive), .viol(viol));

  initial begin
    #20000000000;
    $display("SDX E2E FAIL: watchdog done=%b viol=%0d", done, viol);
    $finish;
  end

  always @(posedge done) begin
    #2000000;
    if (!fail && viol == 0) $display("SDX E2E PASS");
    else $display("SDX E2E FAIL: checker violations=%0d", viol);
    $finish;
  end
endmodule
