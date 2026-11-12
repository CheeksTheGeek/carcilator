// EXPECT-ERROR: 16.12.22: a sequence that admits an empty match is not allowed as a property
module t; bit clk, a;
  assert property (@(posedge clk) a[*0]);
endmodule
