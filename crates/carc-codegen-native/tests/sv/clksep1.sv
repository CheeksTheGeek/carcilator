// One clock-reading comb step (`g0`) among cold wires: fewer than half a cluster of clock readers, so
// there is nothing to separate and the schedule's own order must be kept (v8-wake2, E902: 5 steps).
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] a = 1, b = 3;
  reg en0 = 1;
  reg [31:0] s0 = 0, sum = 0;
  reg [7:0] n = 0;
  wire [7:0] c0 = a + 8'd1;
  wire [7:0] c1 = a ^ 8'd5;
  wire g0 = clk & en0;
  wire [7:0] c2 = b + a;
  wire [7:0] c3 = a - b;
  wire [7:0] c4 = c0 ^ c1;
  wire [7:0] c5 = c2 + c3;
  wire [7:0] c6 = c4 + c5;
  wire [7:0] c7 = c6 ^ b;
  wire [7:0] c8 = c7 - a;
  always @(posedge g0) s0 <= s0 + {24'b0, c1} + {24'b0, c8};
  always @(posedge clk) begin
    n <= n + 8'd1;
    sum <= sum + {24'b0, c4} + {24'b0, c7};
    if (n == 8'd33) en0 <= 1'b0;
    if (n[2:0] == 3'd7) begin
      a <= a + 8'd3;
      b <= b ^ a;
    end
    if (n == 8'd100) begin
      $display("s0=%h sum=%h", s0, sum);
      $finish;
    end
  end
endmodule
