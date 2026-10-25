module timing;
  logic clk = 0;
  logic [3:0] cnt = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 4'd1;
    #1;
    if (cnt == 4'd5) $display("cnt=%d", cnt);
  end
  initial begin
    #100;
    $finish;
  end
endmodule
