// LRM 21.7.1.1-21.7.1.2, 21.7.2.1-21.7.2.2: header, $dumpvars section at the end of the time
// step, scalar and vector value formats, x/z, shortest vector form, real as %.16g, ordered times,
// only the variables that changed appear.
`timescale 1ns/1ns
module top;
  reg [7:0] v;
  reg s;
  real r;
  integer i;
  reg [3:0] four;
  reg [2:0] u;  // never written: x (LRM 6.8)
  reg su;
  initial begin
    $dumpfile("p_basic.vcd");
    $dumpvars;
    s = 0; v = 8'h0a; r = 1.5; i = -1; four = 4'bz;
    #5 s = 1; v = 8'bx10; four = 4'b0x10;
    #5 v = 8'b1; r = 2.25e-5;
    #5 s = 1'bz; v = 8'bzzzz_xx00;
    #5 $finish;
  end
endmodule
