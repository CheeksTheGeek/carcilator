// size probe: N copies of ODELAYE3 (parameter N via -GN=...)
`timescale 1ns/1ps
module tb #(parameter N = 1);
  glbl glbl();
  reg clk = 0; always #5 clk = ~clk;
  reg d = 0; always #7 d = ~d;
  wire [N-1:0] q;
  genvar i;
  generate for (i = 0; i < N; i = i + 1) begin : g
    ODELAYE3 #(.CASCADE("NONE"), .DELAY_FORMAT("TIME"), .DELAY_TYPE("VARIABLE"), .DELAY_VALUE(100), .REFCLK_FREQUENCY(400.0),
               .SIM_DEVICE("ULTRASCALE_PLUS"), .UPDATE_MODE("ASYNC")) u
      (.CASC_IN(1'b0), .CASC_RETURN(1'b0), .CE(1'b0), .CLK(clk), .CNTVALUEIN(9'd0), .EN_VTC(1'b1), .INC(1'b1),
       .LOAD(1'b0), .ODATAIN(d), .RST(1'b0), .DATAOUT(q[i]));
  end endgenerate
  initial begin #1000 $display("q=%b", q); $finish; end
endmodule
