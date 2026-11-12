// EXPECT-ERROR: 16.15: disable iff cannot be nested
module t; bit clk, a, r1, r2;
  property p; disable iff (r1) a; endproperty
  assert property (@(posedge clk) disable iff (r2) p);
endmodule
