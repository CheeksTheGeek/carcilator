// size probe: N copies of OSERDESE3 (+ our SIP stand-in)
`timescale 1ns/1ps
module tb #(parameter N = 1);
  glbl glbl();
  reg clk = 0; always #5 clk = ~clk;
  reg clk4 = 0; always #1.25 clk4 = ~clk4;
  reg [7:0] d = 8'h5a; always @(posedge clk) d <= d + 1;
  wire [N-1:0] q;
  genvar i;
  generate for (i = 0; i < N; i = i + 1) begin : g
    OSERDESE3 #(.SIM_DEVICE("ULTRASCALE_PLUS"), .DATA_WIDTH(8), .INIT(0)) u
      (.CLK(clk4), .CLKDIV(clk), .D(d), .RST(1'b0), .T(1'b0), .OQ(q[i]), .T_OUT());
  end endgenerate
  initial begin #1000 $display("q=%b", q); $finish; end
endmodule
