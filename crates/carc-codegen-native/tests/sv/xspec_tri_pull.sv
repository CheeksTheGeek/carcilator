module leaf (input a, input b);
  tri1 a;
  tri0 b;
  initial #1 $display("%b %b", a, b);
endmodule
module t;
  wire z = 'z;
  wire z0 = 'z;
  leaf miss (.a(), .b());
  leaf zin (.a(z), .b(z0));
  leaf one (.a(1'b0), .b(1'b1));
  initial #2 $finish;
endmodule
