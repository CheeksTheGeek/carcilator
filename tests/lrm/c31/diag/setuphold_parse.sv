module t; reg clk, d; reg n; wire dd, dc; specify $setuphold(posedge clk, d, 1, 1, n, , , dc, dd); endspecify initial $finish; endmodule
