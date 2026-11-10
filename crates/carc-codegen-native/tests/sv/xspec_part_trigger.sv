// A combinational process sensitive to bits of four-state variables (narrow and wide) that go X and back.
module tb;
  reg clk = 0;
  reg [15:0] a;
  reg [99:0] w;
  reg [7:0] hi, lo;
  reg [3:0] mid;
  reg x_en = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    a <= x_en ? {a[15:8], 8'bx0x0x0x0} : a + 16'd257;
    w <= {w[98:0], ~w[99]} ^ (x_en ? 100'bx : 100'd0);
  end
  always @* begin
    hi = a[15:8];
    lo = a[7:0] ^ 8'h0f;
    mid = w[43:40] + 4'd1;
  end
  initial begin
    a = 16'h1234; w = 100'h0;
    repeat (4) #10 $display("t=%0t a=%h hi=%h lo=%b mid=%b w=%h", $time, a, hi, lo, mid, w);
    x_en = 1;
    repeat (3) #10 $display("t=%0t a=%h hi=%h lo=%b mid=%b w=%h", $time, a, hi, lo, mid, w);
    x_en = 0;
    repeat (3) #10 $display("t=%0t a=%h hi=%h lo=%b mid=%b w=%h", $time, a, hi, lo, mid, w);
    $finish;
  end
endmodule
