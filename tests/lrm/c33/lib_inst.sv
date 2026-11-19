module top;
  leaf u1();
  leaf u2();
  only_a ua();
endmodule
config lib_inst;
  design work.top;
  default liblist libb liba;
  instance top.u2 liblist liba;
endconfig
module t; initial #1 $finish; endmodule
