// A division by a variable can be a division by zero, which is X: no elision.
module t;
  logic clk;
  logic [3:0] a, d, q;
  initial begin clk = 0; a = 4'd9; d = 4'd0; end
  always #5 clk = ~clk;
  always @(posedge clk) begin
    q <= a / d;
    d <= d + 4'd1;
  end
  initial begin
    #7 $display("q=%b", q);
    #10 $display("q=%b", q);
    #10 $display("q=%b", q);
    $finish;
  end
endmodule
