module leaf #(parameter P = 1, parameter Q = 2); initial $display("leaf P=%0d Q=%0d %m", P, Q); endmodule
module top;
  leaf u1();
  leaf #(.Q(9)) u2();
  leaf u3();
endmodule
config cfg_p;
  design work.top;
  default liblist work;
  instance top.u1 use #(.P(5));
  instance top.u3 use work.leaf #(.P(7), .Q(8));
endconfig
module t; initial #1 $finish; endmodule
