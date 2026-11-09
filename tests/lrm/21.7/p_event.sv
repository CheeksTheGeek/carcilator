// LRM 21.7.2.2: an event is dumped as a scalar "1<code>" at the time step it triggers.
`timescale 1ns/1ns
module top;
  event e;
  reg a;
  initial begin
    $dumpfile("p_event.vcd");
    a = 0;
    $dumpvars;
    #5 -> e;
    #5 a = 1; -> e;
    #5 $finish;
  end
endmodule
