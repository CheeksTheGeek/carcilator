// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Quick-simulator character dump of hdmi_src -> hdmi_scr (tiny raster, no audio) for crates/hdmi/examples/check_scr_dump.rs. Usage: iverilog -g2012 rtl/hdmi_ref/hdmi_src.sv
// rtl/hdmi2_ref/hdmi_scr.sv rtl/hdmi2_ref/tb_scr_dump.sv; vvp a.out +FAULT=n +FRAMES=n > dump.txt
`timescale 1ps/1ps
module tb_scr_dump;
  logic clk = 0;
  always #20000 clk = ~clk;
  logic rst_n = 0;
  initial #1000000 rst_n = 1;
  integer fv = 0, nfr = 6;
  logic [7:0] fault = 8'd0;
  initial begin
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    if ($value$plusargs("FRAMES=%d", nfr)) ;
  end
  wire [9:0] c0, c1, c2, o0, o1, o2;
  wire [31:0] sscps;
  wire scrambling;
  hdmi_src #(.TMDS_HZ(25000000), .FS(0)) src (.clk(clk), .rst_n(rst_n), .hdmi_en(1'b1), .ai_en(1'b0), .fault(8'd0), .ch0(c0), .ch1(c1), .ch2(c2));
  hdmi_scr scr (.clk(clk), .rst_n(rst_n), .en(1'b1), .fault(fault), .i0(c0), .i1(c1), .i2(c2), .o0(o0), .o1(o1), .o2(o2), .sscps(sscps), .scrambling(scrambling));
  integer n = 0;
  integer fsrc;
  initial begin fsrc = $fopen("src_dump.txt", "w"); end
  always @(posedge clk) if (rst_n) begin
    $display("%h %h %h", o0, o1, o2);
    $fdisplay(fsrc, "%h %h %h", c0, c1, c2);
    n = n + 1;
    if (n >= 1800 * nfr) $finish;
  end
endmodule
