module t; localparam int M = 9; case (M) 1: begin : a end 2: begin : b end endcase initial #1 $finish; endmodule
