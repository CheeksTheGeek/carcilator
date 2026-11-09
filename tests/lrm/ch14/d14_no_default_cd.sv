// EXPECT-ERROR: 14.11: ## with no default clocking
module t; bit clk;
 initial begin ##1; end endmodule
