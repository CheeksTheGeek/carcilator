// a combinational unit with a unique case without default stays static
module top;
  logic clk = 0;
  logic [1:0] sel = 0;
  logic [7:0] y;
  always #5 clk = ~clk;
  always_ff @(posedge clk) sel <= sel + 2'd1;
  always_comb begin
    y = 8'd0;
    unique case (sel)
      2'd0: y = 8'd10;
      2'd1: y = 8'd20;
      2'd2: y = 8'd30;
    endcase
  end
  always @(negedge clk) $display("sel=%0d y=%0d", sel, y);
  initial begin #60 $finish; end
endmodule
