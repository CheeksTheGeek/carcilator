// EXPECT-ERROR: 17.4: a const-cast actual of a checker may only be used in assertions of the checker
checker c(logic [3:0] a, event ck); bit [3:0] y; always_comb y = a; endchecker
module t; bit clk; bit [3:0] v; c u(const'(v), posedge clk); endmodule
