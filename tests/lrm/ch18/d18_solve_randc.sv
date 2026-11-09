// EXPECT-ERROR: 18.5.10: randc variables shall not be specified in solve-before
class C; randc bit [3:0] v; rand bit [3:0] w; constraint c { solve v before w; } endclass
module t; endmodule
