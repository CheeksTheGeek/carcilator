module c; int g; initial g = t.top; endmodule
module t; int top = 5; c u(); initial #1 $finish; endmodule
