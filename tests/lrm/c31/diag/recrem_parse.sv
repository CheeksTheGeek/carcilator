module t; reg clk, rst; reg n; specify $recrem(posedge rst, posedge clk, 1, 1, n); endspecify initial $finish; endmodule
