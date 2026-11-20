module top;
  leaf u1();
  leaf u2();
  only_a ua();
endmodule
config lib_ab;
  design work.top;
  default liblist liba libb;
endconfig
module t; initial #1 $finish; endmodule
