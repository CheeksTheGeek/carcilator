// Flops no unit reads but their own writer are stored in place; the units keep both bodies (the fast one runs when every
// input is known). One counter reads itself and keeps a shadow (lane v8-xfloor).
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] n = 0, a, b, c;
  reg [7:0] k;
  always @(posedge clk) n <= n + 8'd1;
  always @(posedge clk) a <= n;
  always @(posedge clk) if (n[0]) b <= a ^ n;
  always @(posedge clk) c[3:0] <= n[3:0];
  always @(posedge clk) k <= (n == 8'd5) ? 8'hxx : n;
  initial begin
    repeat (10) begin
      @(negedge clk);
      $display("n=%0d a=%b b=%b c=%b k=%b", n, a, b, c, k);
    end
    $finish;
  end
endmodule
