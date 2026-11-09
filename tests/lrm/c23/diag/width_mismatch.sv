module m(input [7:0] a); endmodule
module t; wire [3:0] w = 0; m u(.a(w)); initial begin #1 $finish; end endmodule
