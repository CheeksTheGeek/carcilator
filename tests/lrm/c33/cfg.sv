`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module leaf; initial $display("leaf-default"); endmodule
module top;
  leaf u1();
  leaf u2();
endmodule
config cfg1;
  design work.top;
  default liblist work;
  instance top.u2 use work.leaf2;
endconfig
module leaf2; initial $display("leaf-two"); endmodule
module t; initial begin #1 $finish; end endmodule
