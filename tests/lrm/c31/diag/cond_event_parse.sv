module t; reg clk, d, en; specify $setup(d &&& en, posedge clk, 1); endspecify initial $finish; endmodule
