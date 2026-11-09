// LRM 21.7.1.3: $dumpvars starts the dump at the end of the time step it runs in.
`timescale 1ns/1ns
module top;
  reg [3:0] c;
  initial begin
    $dumpfile("p_late.vcd");
    c = 0;
    #10 c = 1;
    #10 $dumpvars;
    #10 c = 2;
    #10 $finish;
  end
endmodule
