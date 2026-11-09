// EXPECT-ERROR: 16.4: a deferred assertion action may not be an assignment
module t; bit x; int n;
 initial assert #0 (x) else n = 1;
endmodule
