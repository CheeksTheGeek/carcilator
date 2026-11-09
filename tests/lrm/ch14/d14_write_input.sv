// EXPECT-ERROR: 14.3: writing an input clockvar is illegal
module t; bit clk; logic d;
 clocking cb @(posedge clk); input d; endclocking
 initial cb.d <= 1; endmodule
