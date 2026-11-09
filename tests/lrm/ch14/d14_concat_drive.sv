// EXPECT-ERROR: 14.16: concatenation not allowed as clockvar_expression
module t; bit clk; logic a, b;
 clocking cb @(posedge clk); output a; output b; endclocking
 initial {cb.a, cb.b} <= 2; endmodule
