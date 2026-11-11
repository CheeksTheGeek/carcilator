// Control of xspec_unique_flush: a selector that is still X when the time step ends is reported
// once (LRM 12.5.3.1, matured in the Observed region); setting it later reports nothing.
module top;
  logic [3:0] b;
  logic [7:0] q;
  always_comb begin
    q = 8'h0;
    unique case (b)
      4'd1: q = 8'h33;
      4'd2: q = 8'h44;
    endcase
  end
  initial begin
    #5 $display("q=%h", q);
    b = 4'd1;
    #1 $display("q=%h", q);
    $finish;
  end
endmodule
