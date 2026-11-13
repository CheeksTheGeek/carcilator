// LRM 21.7.3.1: $dumpports can be used in source that also contains $dumpvars; each writes its own file.
`timescale 1ns/1ns
module dut(input a, output o);
  assign o = a;
endmodule
module top;
  reg a;
  wire o;
  dut u(a, o);
  initial begin
    $dumpfile("q_both_vars.vcd");
    $dumpvars;
    $dumpports(u, "q_both_ports.vcd");
    a = 0;
    #2 a = 1;
    #2 $finish;
  end
endmodule
