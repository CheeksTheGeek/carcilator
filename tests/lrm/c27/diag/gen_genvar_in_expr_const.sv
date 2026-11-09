module t; for (genvar i = 0; i < 4; i++) begin : g wire [i:0] w = '0; end initial begin #1 $display("w=%0d", $bits(g[3].w) * 2); $finish; end endmodule
