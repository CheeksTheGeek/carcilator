// EXPECT-ERROR: 16.17: expect is a procedural statement
module t; bit clk, a;
  expect (@(posedge clk) a);
endmodule
