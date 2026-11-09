// EXPECT-ERROR: 14.12: two default clockings in one module
module t; bit clk;
 default clocking a @(posedge clk); endclocking
 default clocking b @(negedge clk); endclocking
 endmodule
