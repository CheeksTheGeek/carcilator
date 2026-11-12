// EXPECT-ERROR: 16.9.3: an automatic variable is illegal in the gating expression of $past
module t; bit clk, a;
  always @(posedge clk) begin
    automatic bit g = 1;
    assert property (@(posedge clk) $past(a, 1, g) |-> a);
  end
endmodule
