// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// F10 (checked, NOT a bug): IDELAYE3 (Xilinx unisim, `always @(*) tap_out <= #delay_value data_mux;`, which the frontend warns about as
// COMBDLY) fed a DQ-like stream: one new bit every 625 ps (DDR4-1600 beat), DELAY_VALUE 1000 ps (> one beat, like LiteDRAM's read-
// leveling taps). Result: iverilog and Carcilator reproduce the 32-bit stream 1000 ps late (MATCH), so the read-path IDELAYE3 is
// not what made the LiteDRAM reads X (see F9).
// run: run3.sh f10_idelaye3_stream <patched unisims>/IDELAYE3.v <unisims>/glbl.v
`timescale 1ps/1ps
module tb;
  glbl glbl();
  reg clk = 0; always #1250 clk = ~clk;
  reg rst = 1, d = 0;
  wire o;
  IDELAYE3 #(.CASCADE("NONE"), .DELAY_FORMAT("TIME"), .DELAY_SRC("IDATAIN"), .DELAY_TYPE("FIXED"), .DELAY_VALUE(1000),
             .REFCLK_FREQUENCY(400.0), .SIM_DEVICE("ULTRASCALE_PLUS"), .UPDATE_MODE("ASYNC"), .IS_CLK_INVERTED(0), .IS_RST_INVERTED(0)) id
    (.CASC_IN(1'b0), .CASC_RETURN(1'b0), .CE(1'b0), .CLK(clk), .CNTVALUEIN(9'd0), .DATAIN(1'b0), .EN_VTC(1'b0), .IDATAIN(d),
     .INC(1'b0), .LOAD(1'b0), .RST(rst), .DATAOUT(o), .CNTVALUEOUT());
  reg [31:0] pat = 32'hb5a3_c96e;     // stimulus: 32 bits, 625 ps apart
  integer i, n_in = 0, n_out = 0;
  reg [31:0] got = 0;
  time t_first_out = 0;
  always @(o) begin n_out = n_out + 1; end
  initial begin
    #20000 rst = 0;
    #20000;
    for (i = 0; i < 32; i = i + 1) begin
      d = pat[i]; #625;
    end
    #5000;
    $display("input edges expected %0d, IDELAYE3 output edges %0d (transport delay: equal)", 0, n_out);
    $finish;
  end
  // sample the output every 625 ps, aligned 1000 ps behind the stimulus
  integer k = 0;
  initial begin
    #(40000 + 1000 + 312);
    for (k = 0; k < 32; k = k + 1) begin got[k] = o; #625; end
    $display("pattern in  %b", pat);
    $display("pattern out %b %s", got, (got === pat) ? "MATCH" : "MISMATCH");
  end
endmodule
