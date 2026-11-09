// LRM 21.7.2.3: $timescale is the simulation precision; times are in precision ticks.
`timescale 10ns/1ns
module top;
  reg a;
  initial begin
    $dumpfile("p_timescale.vcd");
    a = 0;
    $dumpvars;
    #5 a = 1;
    #5.5 a = 0;
    $finish;
  end
endmodule
