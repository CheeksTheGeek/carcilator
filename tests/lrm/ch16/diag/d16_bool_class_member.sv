// EXPECT-ERROR: 16.6: a non-static class member shall not appear in an assertion expression
class C; int v; endclass
module t; bit clk; C c = new;
  assert property (@(posedge clk) c.v == 0);
endmodule
