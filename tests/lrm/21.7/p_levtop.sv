// LRM 21.7.1.2: levels alone: the top-level modules
`timescale 1ns/1ns
module leaf; reg [1:0] l; initial l = 2; endmodule
module mid; reg [1:0] m; leaf lf(); initial m = 1; endmodule
module top;
  reg a; reg [1:0] b;
  mid md();
  initial begin
    $dumpfile("p_levtop.vcd");
    a = 1; b = 3;
    $dumpvars(1);
    #1 $finish;
  end
endmodule
