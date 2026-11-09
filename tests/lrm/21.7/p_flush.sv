// LRM 21.7.1.6: after $dumpflush the file holds everything dumped so far, and dumping goes on.
`timescale 1ns/1ns
module top;
  reg c = 0;
  initial begin
    $dumpfile("p_flush.vcd");
    $dumpvars;
    #1 c = 1;
    #1 c = 0;
    #1 $dumpflush;
    $system("cp p_flush.vcd p_flush.mid");
    #1 c = 1;
    #1 $finish;
  end
endmodule
