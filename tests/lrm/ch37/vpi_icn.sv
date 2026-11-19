module drv(output wire o); assign o = 1'b1; endmodule
module rcv(input wire i, output wire q); assign q = ~i; endmodule
module t;
  interconnect ic;
  wire y, w;
  drv u1(.o(ic));
  rcv u2(.i(ic), .q(y));
  nettype logic [3:0] nt4;
  nt4 nv;
  assign nv = 4'd6;
  initial #2 $finish;
endmodule
