module leaf ();
  logic [31:0] v;
  initial $display("%m v=%h", v);
endmodule
module wrap (); /* verilator no_inline_module */
  leaf l ();
endmodule
module t;
  leaf direct ();
  wrap w ();
  initial #1 $finish;
endmodule
