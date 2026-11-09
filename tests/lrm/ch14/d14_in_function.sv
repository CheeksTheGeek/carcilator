// EXPECT-ERROR: 14.7: clocking block inside a function
module t; bit clk;
 function void f(); clocking cb @(posedge clk); endclocking endfunction endmodule
