module t; reg clk, d; specify $nosuchcheck(d, posedge clk, 1); endspecify endmodule
