module t; int k = 1; for (genvar i = 0; i < 3; i++) begin : g int v; end initial $display("%0d", g[k].v); endmodule
