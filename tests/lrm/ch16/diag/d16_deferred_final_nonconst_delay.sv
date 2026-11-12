// EXPECT-ERROR: 16.4: a deferred assertion takes #0 or final only
module t; bit a;
  always_comb assert #5 (a);
endmodule
