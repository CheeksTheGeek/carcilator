module t; reg clk, d; reg n; specify $setup(d, posedge clk, 1, n); endspecify initial $finish; endmodule
