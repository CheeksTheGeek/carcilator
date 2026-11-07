// Clock-reading comb steps next to cold steps: `g0`/`g1`/`g2` are gated clocks (a clock AND an
// enable), the `c*` wires read `a`/`b`, which change once in eight cycles. With the clock-reading
// steps in clusters of their own, a clock toggle does not run the `c*` steps.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] a = 1, b = 3;
  reg en0 = 0, en1 = 1;
  reg [31:0] sum = 0, s0 = 0, s2 = 0;
  reg [7:0] n = 0;
  wire g0 = clk & en0;
  wire [7:0] c0 = a + 8'd1;
  wire [7:0] c1 = a ^ 8'd5;
  wire [7:0] c2 = b + a;
  wire g1 = clk & en1;
  wire [7:0] c3 = a - b;
  wire [7:0] c4 = c0 ^ c1;
  wire [7:0] c5 = c2 + c3;
  wire g2 = clk & en0;
  wire [7:0] c6 = c4 + c5;
  wire [7:0] c7 = c6 ^ b;
  wire [7:0] c8 = c7 - a;
  always @(posedge g1) sum <= sum * 3 + {24'b0, c4} + {24'b0, c5} + {24'b0, c8};
  always @(posedge g0) s0 <= s0 + {24'b0, c1};
  always @(posedge g2) s2 <= s2 + {24'b0, c7};
  always @(posedge clk) begin
    n <= n + 8'd1;
    if (n[2:0] == 3'd7) begin
      a <= a + 8'd3;
      b <= b ^ a;
    end
    if (n == 8'd33) en0 <= 1'b1;
    if (n == 8'd100) begin
      $display("sum=%h s0=%h s2=%h a=%h b=%h", sum, s0, s2, a, b);
      $finish;
    end
  end
endmodule
