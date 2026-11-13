// LRM 21.7.3.4: $dumpportslimit(size, file) stops the dump when the file would pass `size` bytes and
// leaves a comment saying so.
`timescale 1ns/1ns
module dut(input a, output o);
  assign o = a;
endmodule
module top;
  reg a;
  wire o;
  dut u(a, o);
  initial begin
    $dumpports(u, "q_limit.vcd");
    $dumpportslimit(400, "q_limit.vcd");
    a = 0;
    repeat (20) #1 a = ~a;
    $finish;
  end
endmodule
