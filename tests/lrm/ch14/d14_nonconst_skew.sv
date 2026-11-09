// EXPECT-ERROR: 14.4: skew must be a constant expression
module t; bit clk; logic d; int n;
 clocking cb @(posedge clk); input #n d; endclocking endmodule
