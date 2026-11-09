// EXPECT-ERROR: 14.16: blocking assignment to a clockvar
module t; bit clk; logic d;
 clocking cb @(posedge clk); output d; endclocking
 initial cb.d = 1; endmodule
