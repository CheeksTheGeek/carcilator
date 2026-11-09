module t; for (genvar i = 0; i < 3; i++) begin : g localparam int V = i * 2; end initial begin #1 $display("v=%0d", g[2].V); $finish; end endmodule
