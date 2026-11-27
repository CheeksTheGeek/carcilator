// R7: reduced from Xilinx FDCE.v (self-contained, no glbl). The z-test on CLR in a continuous assign
// (`CLR !== 1'bz`) makes carcilator say "Unsupported: tristate in top-level IO: 'CLR'" when the instance port
// is tied to a constant. Removing `&& (CLR !== 1'bz)` makes the build succeed.
// Not fully isolated: smaller forms with the same z-test on a constant-tied port (no parameters / no `assign #100 Q`)
// built fine, so something else in this module (the parameterised reg initialiser or the delayed output assign) takes part.
`timescale 1ps/1ps
module FDCEr #(parameter [0:0] INIT = 1'b0, parameter [0:0] IS_CLR_INVERTED = 1'b0)
 (output Q, input C, input CE, input CLR, input D);
  reg [0:0] IS_CLR_INVERTED_REG = IS_CLR_INVERTED;
  wire CLR_in;
  assign CLR_in = (CLR ^ IS_CLR_INVERTED_REG) && (CLR !== 1'bz);
  reg Q_out;
  assign #100 Q = Q_out;
  always @(posedge C or posedge CLR_in)
    if (CLR_in) Q_out <= 1'b0;
    else if (CE || (CE === 1'bz)) Q_out <= D;
endmodule
module tb;
  reg clk = 0; always #5000 clk = ~clk;
  reg d = 1; wire q;
  FDCEr ff (.C(clk), .CE(1'b1), .CLR(1'd0), .D(d), .Q(q));
  initial begin #100000 $display("q=%b", q); $finish; end
endmodule
