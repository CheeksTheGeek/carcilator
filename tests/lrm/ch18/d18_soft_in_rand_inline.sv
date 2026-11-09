// EXPECT-ERROR: 18.5.14: soft constraint on a randc variable (soft not allowed for randc)
class C; randc bit [3:0] v; constraint c { soft v == 3; } endclass
module t; endmodule
