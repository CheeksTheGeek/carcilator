// LRM 21.7.3.1, 21.7.4.2: several scopes in one call share one file and the identifier codes
// count on across them; the ports of an instance below a named scope are not dumped.
`timescale 1ns/1ns
module leaf(input p, output r);
  assign r = p;
endmodule
module mid(input a, output b);
  wire t;
  leaf l(a, t);
  assign b = ~t;
endmodule
module top;
  reg a1, a2;
  wire b1, b2;
  mid m1(a1, b1);
  mid m2(a2, b2);
  initial begin
    $dumpports(top.m2, top.m1, "q_multi.vcd");
    a1 = 0; a2 = 1;
    #4 a1 = 1;
    #4 $finish;
  end
endmodule
