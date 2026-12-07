// F4 probe: Xilinx MMCME4_ADV unisim (patched copy), LiteDRAM's parameters: does LOCKED rise and do the outputs toggle?
// iverilog: LOCKED=1 at ~0.9 us, CLKOUT0 400 MHz, CLKOUT1 800 MHz.
`timescale 1ns/1ps
module tb;
  glbl glbl();
  reg clk = 0; always #5 clk = ~clk;
  reg rst = 1;
  wire fb, o0, o1, lk;
  MMCME4_ADV #(.BANDWIDTH("OPTIMIZED"), .CLKFBOUT_MULT_F(16), .CLKIN1_PERIOD(10.0), .CLKOUT0_DIVIDE_F(4), .CLKOUT0_PHASE(0),
               .CLKOUT1_DIVIDE(2), .CLKOUT1_PHASE(0), .DIVCLK_DIVIDE(1), .REF_JITTER1(0.01))
    m (.CLKFBIN(fb), .CLKIN1(clk), .PWRDWN(1'b0), .RST(rst), .CLKFBOUT(fb), .CLKOUT0(o0), .CLKOUT1(o1), .LOCKED(lk));
  integer n0 = 0, n1 = 0;
  always @(posedge o0) n0 = n0 + 1;
  always @(posedge o1) n1 = n1 + 1;
  initial begin
    #200 rst = 0;
    #5000 $display("t=%0t LOCKED=%b out0 edges=%0d out1 edges=%0d", $time, lk, n0, n1);
    #5000 $display("t=%0t LOCKED=%b out0 edges=%0d out1 edges=%0d", $time, lk, n0, n1);
    $finish;
  end
endmodule
