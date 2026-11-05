// a zero-delay glitch into a unique case's no-match value is flushed when the process re-runs
// (LRM 12.5.3.1); a no-match that persists is reported when the time step ends
module top;
  logic [1:0] sel = 0;
  logic [7:0] y;
  logic [1:0] sc = 0;
  logic [7:0] yc;
  logic clk = 0;
  always #50 clk = ~clk;
  always_comb begin
    y = 8'd0;
    unique case (sel)
      2'd0: y = 8'd10;
      2'd1: y = 8'd20;
      2'd2: y = 8'd30;
    endcase
  end
  always @(posedge clk) begin
    yc = 8'd0;
    unique case (sc)
      2'd0: yc = 8'd1;
      2'd1: yc = 8'd2;
    endcase
  end
  initial begin
    #5 sel = 2'd3;
    #0 sel = 2'd1;
    #1 $display("y=%0d", y);
    #5 sel = 2'd3;
    #1 $display("y=%0d", y);
    #100 sc = 2'd2;
    #100 $display("yc=%0d", yc);
    $finish;
  end
endmodule
