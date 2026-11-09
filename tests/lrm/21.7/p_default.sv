// LRM 21.7.1.1: with no $dumpfile the file is "dump.vcd".
`timescale 1ns/1ns
module top;
  reg a;
  initial begin
    a = 0;
    $dumpvars;
    #1 a = 1;
    #1 $finish;
  end
endmodule
