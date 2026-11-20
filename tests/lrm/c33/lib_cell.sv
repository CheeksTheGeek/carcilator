module top;
  leaf u1();
  leaf u2();
  only_a ua();
endmodule
config lib_cell;
  design work.top;
  default liblist libb liba;
  cell leaf use liba.leaf;
endconfig
module t; initial #1 $finish; endmodule
