// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-SDX testbench, UHS-II link: host (D0: hk / hd) <-> device (D1: dk / dd) on the link symbol interface + the link rule monitor.
// +SDX_FAULT=<fault> (tools/sdx/negs.txt, group uhs2). The wake process advances simulation time by jump_ps for the long EIDL times of the
// scenario (100 ms after power up). Output: "SDX E2E PASS" or "SDX E2E FAIL ...".
`timescale 1ps/1ps

module tb;
  logic wake = 1'b0;
  wire [63:0] jump_ps;
  initial begin
    forever begin
      #1000;
      if (jump_ps != 64'd0) #(jump_ps);
      wake = ~wake;
    end
  end

  wire hk, dk, done, fail;
  wire [7:0] hd, dd;
  wire [31:0] viol;

  sdx_uhs_host #(.WAKE_PS(2000)) host (.wake(wake), .dk(dk), .dd(dd), .hk(hk), .hd(hd), .jump_ps(jump_ps), .done(done), .fail(fail));
  sdx_uhs_dev #(.WAKE_PS(2000)) dev (.wake(wake), .hk(hk), .hd(hd), .dk(dk), .dd(dd));
  sdx_uhs_mon #(.WAKE_PS(2000)) mon (.wake(wake), .hk(hk), .hd(hd), .dk(dk), .dd(dd), .viol(viol));

  initial begin
    #1000000000000000;
    $display("SDX E2E FAIL: watchdog done=%b viol=%0d", done, viol);
    $finish;
  end

  always @(posedge done) begin
    #2000000;
    if (!fail && viol == 0) $display("SDX E2E PASS");
    else $display("SDX E2E FAIL: scoreboard fail=%b checker violations=%0d", fail, viol);
    $finish;
  end
endmodule
