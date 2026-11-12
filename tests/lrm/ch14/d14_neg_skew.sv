// EXPECT-ERROR: 14.3: a skew delay_control shall be a non-negative constant
module t; bit clk; logic d;
 clocking cb @(posedge clk); input #(-1) d; endclocking endmodule
