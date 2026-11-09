// EXPECT-ERROR: 14.3: clocking signal must exist in the enclosing scope
module t; bit clk;
 clocking cb @(posedge clk); input nosuch; endclocking endmodule
