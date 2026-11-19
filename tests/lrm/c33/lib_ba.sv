module top;
  leaf u1();
  leaf u2();
  only_a ua();
endmodule
config lib_ba;
  design work.top;
  default liblist libb liba;
endconfig
module t; initial #1 $finish; endmodule
