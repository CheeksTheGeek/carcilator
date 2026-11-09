// EXPECT-ERROR: 14.3: duplicate default skew
module t; bit clk; logic d;
 clocking cb @(posedge clk); default input #1; default input #2; input d; endclocking endmodule
