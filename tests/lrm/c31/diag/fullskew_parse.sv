module t; reg a, b; specify $fullskew(posedge a, posedge b, 1, 2); $timeskew(posedge a, posedge b, 1); endspecify initial $finish; endmodule
