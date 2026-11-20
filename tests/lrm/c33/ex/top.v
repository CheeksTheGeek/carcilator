module top;
  adder a1();
  adder a2();
  initial #1 $finish;
endmodule
module m; initial $display("m-rtlLib %m"); endmodule
