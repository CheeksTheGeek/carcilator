// EXPECT-ERROR: 14.11: cycle delay not legal as intra-assignment delay
module t; bit clk; logic d, e;
 default clocking cb @(posedge clk); endclocking
 initial d = ##1 e; endmodule
