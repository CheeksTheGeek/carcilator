primitive udp_inv (output y, input a);
  table 0 : 1; 1 : 0; endtable
endprimitive
interface sbus;
  logic req;
endinterface
program prg(input logic c);
  int pv;
  initial pv = 1;
endprogram
module t;
  class cls #(parameter int N = 2);
    int x;
    function int get(); return x + N; endfunction
  endclass
  logic clk = 0, a = 0, b = 0;
  wire w_and, w_inv, w_u;
  assign w_and = a & b;
  and g1 (w_inv, a, b);
  udp_inv u1 (w_u, a);
  prg p1 (.c(clk));
  sbus sb ();
  virtual sbus vif;
  cls c1;
  let lt(x) = x + 1;
  property pp; @(posedge clk) a |-> b; endproperty
  sequence sq; a ##1 b; endsequence
  as1: assert property (pp) else $display("fail");
  cv1: cover property (@(posedge clk) a);
  assume property (@(posedge clk) 1);
  always_comb begin : ac
    assert (a || !b);
  end
  initial begin
    c1 = new; c1.x = 3; vif = sb;
    #1 clk = 1; a = 1;
    #10 $finish;
  end
endmodule
