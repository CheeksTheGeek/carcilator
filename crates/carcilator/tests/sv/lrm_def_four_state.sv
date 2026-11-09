module t;
  logic [3:0] a; wire w; int i; bit b;
  initial begin $display("a=%b w=%b i=%0d b=%b", a, w, i, b); $finish; end
endmodule
