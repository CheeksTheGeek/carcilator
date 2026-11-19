interface itf;
  logic c, q, d;
  modport flop (input c, d, output q);
endinterface
module dtype (itf.flop ch);
  always_ff @(posedge ch.c) ch.q <= ch.d;
  specify
    (posedge ch.c => (ch.q +: ch.d)) = (5, 6);
    $setup(ch.d, posedge ch.c, 1);
  endspecify
endmodule
module t;
  itf i();
  dtype u(i.flop);
  initial begin i.d = 1; i.c = 0; #1 i.c = 1; #1 $finish; end
endmodule
