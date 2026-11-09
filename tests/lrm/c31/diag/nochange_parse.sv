module t; reg a, b; specify $nochange(posedge a, b, 1, 1); endspecify initial $finish; endmodule
