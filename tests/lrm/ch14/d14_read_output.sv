// EXPECT-ERROR: 14.3: reading an output clockvar is illegal
module t; bit clk; logic d, x;
 clocking cb @(posedge clk); output d; endclocking
 initial x = cb.d; endmodule
