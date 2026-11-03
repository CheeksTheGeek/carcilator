// `u` is read before anything writes it: the X must flow through (no elision).
module t;
  logic clk;
  logic [3:0] u, v, w;
  initial begin clk = 0; v = 4'd2; end
  always #5 clk = ~clk;
  always @(posedge clk) w <= u + v;
  initial begin
    #12 $display("w=%b", w);
    u = 4'd1;
    #10 $display("w=%b", w);
    $finish;
  end
endmodule
