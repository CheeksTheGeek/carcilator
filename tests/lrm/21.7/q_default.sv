// LRM 21.7.3.1: without arguments $dumpports dumps the ports of the module that calls it into
// dumpports.vcd in the current directory; a vector port is declared with its declared range.
`timescale 1ns/1ns
module sub(input [1:0] x, output y);
  assign y = ^x;
  initial $dumpports;
endmodule
module top;
  reg [1:0] x;
  wire y;
  sub u(x, y);
  initial begin
    x = 2'b10;
    #3 x = 2'b11;
    #3 $finish;
  end
endmodule
