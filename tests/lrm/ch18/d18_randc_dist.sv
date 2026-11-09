// EXPECT-ERROR: 18.5.4: dist is not allowed on a randc variable
class C; randc bit [3:0] v; constraint c { v dist {1 := 1, 2 := 1}; } endclass
module t; endmodule
