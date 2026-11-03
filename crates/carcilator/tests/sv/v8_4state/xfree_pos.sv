// Nothing here can hold X or Z once the initial block has run: --four-state elides the planes.
module t;
  logic clk;
  logic [7:0] a, b, c;
  logic [3:0] s;
  int n;
  initial begin
    clk = 0; n = 0;
    a = 8'd3; b = 8'd5; c = 8'd0;
  end
  always #5 clk = ~clk;
  always @(posedge clk) begin
    c <= a + b;
    a <= b ^ c;
    b <= {b[6:0], b[7]} + 8'd1;
    n <= n + 1;
  end
  always @(posedge clk) begin
    s = 4'd0;
    s = s + a[3:0];
    if (n == 6) begin
      $display("a=%0d b=%0d c=%0d s=%0d", a, b, c, s);
      $finish;
    end
  end
endmodule
