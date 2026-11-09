module t; reg clk, d; wire dd; specify $setuphold(posedge clk, d, -1, 2, , , , , dd); endspecify initial $finish; endmodule
