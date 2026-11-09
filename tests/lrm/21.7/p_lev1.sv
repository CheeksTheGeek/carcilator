// LRM 21.7.1.2: level 1: only the variables of the named module
`timescale 1ns/1ns
module leaf; reg [1:0] l; initial l = 2; endmodule
module mid; reg [1:0] m; leaf lf(); initial m = 1; endmodule
module top;
  reg a; reg [1:0] b;
  mid md();
  initial begin
    $dumpfile("p_lev1.vcd");
    a = 1; b = 3;
    $dumpvars(1, top.md);
    #1 $finish;
  end
endmodule
