module top;
  leaf u1();
  leaf u2();
  only_a ua();
endmodule
config lib_cellinst;
  design work.top;
  default liblist libb liba;
  instance top.u1 use liba.leaf;
endconfig
module t; initial #1 $finish; endmodule
