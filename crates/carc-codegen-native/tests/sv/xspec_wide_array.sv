// Arrays of four-state elements wider than 64 bits (VeeR-EL2's instruction-cache RAM: 142-bit words) are native
// two-plane arrays of `[u64; 2K]` elements: they used to keep their units on the event kernel. Whole elements
// and bits of elements, written blocking and non-blocking, read at a constant and at a dynamic position
// (outside the array: X, LRM 7.4.6), with unknown bits and elements nobody wrote.
module tb;
  reg clk = 0;
  reg [2:0] n = 0;
  reg [6:0] a = 0;
  reg [99:0] d = 100'h123456789abcdef0123456789;
  reg [149:0] e = 150'h3ffffffffffffffff;
  logic [99:0] m100 [0:7];
  logic [149:0] m150 [0:3];
  logic [149:0] c150 [0:2];
  wire [99:0] w1 = m100[n];
  wire [149:0] w2 = m150[a[2:0]] ^ {150{n[0]}};
  wire [7:0] w3 = m100[n][43:36];
  wire [149:0] w4 = c150[a[1:0]];
  wire [9:0] w5 = c150[0][59:50] + c150[1][9:0];
  logic [99:0] r100;
  logic [149:0] r150, r4;
  logic [7:0] r3;
  logic [9:0] r5;
  always_comb begin
    c150[0] = e;
    c150[1][99:0] = d;
  end
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 3'd1;
    a <= a + 7'd1;
    d <= {d[98:0], d[99]} ^ 100'h1;
    e <= {e[148:0], ^e};
    m100[n] <= d;
    if (n[0]) m100[n][69:60] <= 10'h3a5;
    if (a == 7'd10) m150[1] <= e;
    if (a == 7'd12) m150[a[1:0]][100:90] <= 11'b1x0z1010101;
    r100 <= w1;
    r150 <= w2;
    r3 <= w3;
    r4 <= w4;
    r5 <= w5;
  end
  initial begin
    repeat (40) begin
      #10 $display("t=%0t n=%0d a=%0d w1=%h r100=%b w2=%h r3=%b r4=%h r5=%b", $time, n, a, w1, r100[99:60], w2, r3, r4, r5);
    end
    $finish;
  end
endmodule
