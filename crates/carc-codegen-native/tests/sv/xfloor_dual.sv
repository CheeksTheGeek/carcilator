// Flops are stored in place when no other clocked unit reads them and their writer reads them only before it stores
// (`n <= n + 1`); the units keep both bodies (the fast one runs when every input is known). `p` is read by its own writer
// after the store, which must see the old value: it keeps its shadow (lane v8-xfloor).
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] n = 0, a, b, c;
  reg [7:0] k, p, p2;
  always @(posedge clk) n <= n + 8'd1;
  always @(posedge clk) a <= n;
  always @(posedge clk) if (n[0]) b <= a ^ n;
  always @(posedge clk) c[3:0] <= n[3:0];
  always @(posedge clk) k <= (n == 8'd5) ? 8'hxx : n;
  always @(posedge clk) begin p <= n + 8'd1; p2 <= p; end
  initial begin
    repeat (10) begin
      @(negedge clk);
      $display("n=%0d a=%b b=%b c=%b k=%b p=%b p2=%b", n, a, b, c, k, p, p2);
    end
    $finish;
  end
endmodule
