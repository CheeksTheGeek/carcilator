module t;
  wire w;
  assign w = 1'b1;
  assign w = 1'b0;
  initial begin #1 $display("w=%b", w); $finish; end
endmodule
