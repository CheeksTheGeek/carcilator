// The per-cluster counters of set bitmap bits (lane v8-xfloor): a cluster of combinational units runs 40 times on known
// inputs (the one-load guard), then an input becomes X (a counter must rise), becomes known again (the epilogue clears
// the stale unknown planes and the counter falls), becomes X again with the same value plane as the known value it
// replaces (X to 0: the value planes are equal, only the unknown plane changes), and a second input follows.
module tb;
  reg clk = 0;
  reg [7:0] n = 0;
  reg [7:0] a = 8'h11, b = 8'h22;
  wire [7:0] s0 = a ^ b;
  wire [7:0] s1 = s0 + 8'd3;
  wire [7:0] s2 = s1 & {b[3:0], a[7:4]};
  wire [7:0] s3 = s2 | s0;
  wire [7:0] s4 = s3 - s1;
  wire [7:0] s5 = {s4[3:0], s2[7:4]};
  wire [7:0] s6 = s5 ^ s3;
  wire [7:0] s7 = n[0] ? s6 : s4;
  wire       p0 = ^s7;
  reg [7:0] r;
  reg r0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 8'd1;
    if (n == 8'd40) a <= 8'bxxxx0000;
    else if (n == 8'd44) a <= 8'h0f;
    else if (n == 8'd48) a <= 8'h00;
    else if (n == 8'd50) a <= 8'bxxxxxxxx;
    else if (n == 8'd52) a <= 8'h00;
    else if (n == 8'd56) b <= 8'bx;
    else if (n == 8'd58) b <= 8'h22;
    else a <= a + 8'd1;
    r <= s7;
    r0 <= p0;
  end
  initial begin
    repeat (70) begin
      #10 $display("t=%0t n=%0d a=%b s0=%b s4=%b s7=%b p0=%b | %b %b", $time, n, a, s0, s4, s7, p0, r, r0);
    end
    $finish;
  end
endmodule
