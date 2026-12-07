// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-SDX testbench, SD Host Controller: the controller model with its driver program (sdhci_sys) <-> the SD card model (sdx_card, scenario
// sdhci) + the SD bus monitor (sdx_mon). +SDX_SC=sdhci +SDX_FAULT=<fault> (tools/sdx/negs.txt, group hc). Output: "SDX E2E PASS" / "FAIL ...".
`timescale 1ps/1ps

module tb;
  parameter longint WATCH_US = 1000000;

  logic wake = 1'b0;
  always #1000 wake = ~wake;

  wire h_clk, h_cmd_o, h_cmd_oe, c_cmd_o, c_cmd_oe;
  wire [3:0] h_dat_o, h_dat_oe, c_dat_o, c_dat_oe;
  wire cmd = (h_cmd_o | ~h_cmd_oe) & (c_cmd_o | ~c_cmd_oe);
  wire [3:0] dat = (h_dat_o | ~h_dat_oe) & (c_dat_o | ~c_dat_oe);
  wire done, fail;
  wire [63:0] jump_ps;
  wire [31:0] viol;

  sdhci_sys #(.WAKE_PS(2000)) host (.wake(wake), .cmd(cmd), .dat(dat), .clk(h_clk), .cmd_o(h_cmd_o), .cmd_oe(h_cmd_oe), .dat_o(h_dat_o),
      .dat_oe(h_dat_oe), .jump_ps(jump_ps), .done(done), .fail(fail));

  sdx_card #(.WAKE_PS(2000)) card (.wake(wake), .clk(h_clk), .cmd(cmd), .dat(dat), .cmd_o(c_cmd_o), .cmd_oe(c_cmd_oe), .dat_o(c_dat_o),
      .dat_oe(c_dat_oe));

  sdx_mon #(.WAKE_PS(2000)) mon (.wake(wake), .clk(h_clk), .cmd(cmd), .dat(dat), .h_cmd_oe(h_cmd_oe), .h_dat_oe(h_dat_oe), .c_cmd_oe(c_cmd_oe),
      .c_dat_oe(c_dat_oe), .viol(viol));

  initial begin
    #(WATCH_US * 1000000);
    $display("SDX E2E FAIL: watchdog (%0d us) done=%b viol=%0d", WATCH_US, done, viol);
    $finish;
  end

  always @(posedge done) begin
    #2000000;
    if (!fail && viol == 0) $display("SDX E2E PASS");
    else $display("SDX E2E FAIL: driver / controller fail=%b checker violations=%0d", fail, viol);
    $finish;
  end
endmodule
