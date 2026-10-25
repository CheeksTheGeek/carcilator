module tb;
  logic [7:0] a, b;
  initial begin
    a = 8'd5; b = a + 8'd3;
    $display("b=%0d", b);
    $finish;
  end
endmodule
