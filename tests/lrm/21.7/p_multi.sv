// LRM 21.7.1.2: $dumpvars can run several times at one simulation time; every call adds.
`timescale 1ns/1ns
module sub; reg [1:0] q; initial q = 1; endmodule
module top;
  reg a;
  reg [1:0] b;
  sub u();
  initial begin
    $dumpfile("p_multi.vcd");
    a = 1; b = 2;
    $dumpvars(1, top.u);
    $dumpvars(1, top.b);
    #3 b = 3;
    #3 $finish;
  end
endmodule
