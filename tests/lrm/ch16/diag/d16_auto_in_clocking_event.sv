// EXPECT-ERROR: 16.14.6: it shall be illegal to use automatic variables in clocking events
module t; bit clk, a;
  always @(posedge clk) begin
    automatic bit c = clk;
    assert property (@(posedge c) a);
  end
endmodule
