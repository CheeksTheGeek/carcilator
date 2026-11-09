// EXPECT-ERROR: 14.16: continuous assignment to a clockvar
module t; bit clk; logic d;
 clocking cb @(posedge clk); output d; endclocking
 assign cb.d = 1; endmodule
