// LRM 21.7.1.1: $dumpfile alone dumps nothing and creates no file (the p_nodump.vcd must not exist).
`timescale 1ns/1ns
module top;
  reg a;
  initial begin
    $dumpfile("p_nodump.vcd");
    a = 0;
    #1 a = 1;
    $finish;
  end
endmodule
