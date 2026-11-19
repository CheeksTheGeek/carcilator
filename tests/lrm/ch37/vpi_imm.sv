module t;
  logic [3:0] a = 4'd3, b = 4'd3;
  logic en = 1;
  property pp(x, local input logic y); @(posedge en) x == y; endproperty
  sequence sq(x, y); x ##1 y; endsequence
  ia: assert (a == b) else $display("ia");
  ib: assert #0 (a != 0);
  ic: assume final (en);
  id: cover (a > 1);
  initial #5 $finish;
endmodule
