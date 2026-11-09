`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module leaf #(parameter int W = 4) (input logic [W-1:0] i, output logic [W-1:0] o);
  assign o = ~i;
  int local_v = W;
  function automatic int getw(); return W; endfunction
  function automatic int up_top(); return t.top_v; endfunction   // upward name reference to the top module
endmodule
module mid #(parameter int N = 2) ();
  logic [3:0] a = 4'h5; logic [3:0] y;
  leaf #(.W(4)) l0 (.i(a), .o(y));
  leaf #(.W(N+2)) l1 (.i('0), .o());
  int mid_v = 10;
  function int f(); return mid_v + 1; endfunction
endmodule
module mod_nested;
  module inner_m; int q = 3; endmodule
  inner_m im();
endmodule
module with_defparam; parameter P = 1; endmodule
module sub_dot(input logic [7:0] pa, output logic [7:0] pb); assign pb = pa + 8'd1; endmodule
module sub_named(input logic [7:0] x, output logic [7:0] y); assign y = x + 8'd2; endmodule
module sub_pos(input logic [7:0] a, output logic [7:0] b); assign b = a + 8'd3; endmodule
module leaf2 #(parameter int IDX = 0) (output int k); assign k = IDX; endmodule
module t;
  mid #(.N(3)) m();
  mid m2();
  mod_nested nn();
  with_defparam wd();
  defparam wd.P = 9;
  int top_v = 100;
  logic [7:0] pa = 8'd10, pb, pc, pd, pe;
  sub_dot sd1(.*);
  sub_named sd2(.x(pa), .y(pc));
  sub_pos sd3(pa, pd);
  sub_named sd4(.x(pa), .y());
  int ks [3];
  for (genvar g = 0; g < 3; g++) leaf2 #(.IDX(g)) ig (.k(ks[g]));
  leaf2 ia [3] (.k());
  initial begin
    #1;
    `CHK("23.6.hier-down", m.mid_v == 10)
    `CHK("23.6.hier-down-2", m.l0.local_v == 4)
    `CHK("23.6.hier-param", m.l1.W == 5)
    `CHK("23.6.hier-func", m.f() == 11)
    `CHK("23.6.hier-func-in-child", m.l0.getw() == 4)
    `CHK("23.10.param-override-named", m.N == 3 && m2.N == 2)
    `CHK("23.10.defparam", wd.P == 9)
    `CHK("23.4.nested-module-instance", nn.im.q == 3)
    `CHK("23.8.upward-name-ref", m.l0.up_top() == 100)
    `CHK("23.3.2.port-out", m.y == 4'ha)
    `CHK("23.3.2.dot-star", pb == 8'd11)
    `CHK("23.3.2.named", pc == 8'd12)
    `CHK("23.3.2.positional", pd == 8'd13)
    `CHK("23.3.2.named-unconnected-output", sd4.x == 8'd10)
    `CHK("23.9.root-qualified", $root.t.top_v == 100)
    `CHK("23.7.root-member-select", $root.t.m.mid_v == 10)
    `CHK("27.4.genloop-instances", ks[0] == 0 && ks[1] == 1 && ks[2] == 2)
    `CHK("23.3.instance-array-name", ia[1].IDX == 0)
    $finish;
  end
endmodule
