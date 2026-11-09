module t; for (genvar i = 0; i < 2; i++) begin : g int local_v = i; end initial #1 $finish; endmodule
