module m(input a = 1'b1); initial $display("a=%b", a); endmodule
module t; m u(.*); initial #1 $finish; endmodule
