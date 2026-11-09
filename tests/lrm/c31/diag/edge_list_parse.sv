module t; reg clk, d; specify $setup(d, edge[01, 10] clk, 1); endspecify initial $finish; endmodule
