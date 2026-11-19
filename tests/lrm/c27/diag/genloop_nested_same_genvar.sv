module t; genvar i; for (i = 0; i < 2; i++) begin : a for (i = 0; i < 2; i++) begin : b end end endmodule
