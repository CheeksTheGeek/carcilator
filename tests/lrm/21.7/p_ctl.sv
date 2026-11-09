// LRM 21.7.1.3-21.7.1.4: $dumpoff dumps every variable as x and stops the dump; $dumpon dumps the
// current values and resumes; $dumpall checkpoints; a $dumpoff before $dumpvars does nothing.
`timescale 1ns/1ns
module top;
  reg [3:0] c;
  reg s;
  initial begin
    $dumpfile("p_ctl.vcd");
    $dumpoff;
    c = 1; s = 0;
    $dumpvars;
    #10 c = 2;
    #10 $dumpoff; c = 3;
    #10 c = 4; s = 1;
    #10 $dumpon;
    #10 c = 5;
    #10 $dumpall;
    #10 s = 0;
    $finish;
  end
endmodule
