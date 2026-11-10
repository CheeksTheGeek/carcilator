// A chain of combinational units (one cluster of the static schedule) over an input that is sometimes unknown:
// while every input the cluster reads from outside is known the fast bodies run one after the other without their
// own unknown-plane tests; an unknown input sends the whole sequence through the entries of the units.
module tb;
  reg clk = 0;
  reg [3:0] n = 0;
  reg [7:0] a;                 // X until written
  reg [7:0] b = 8'h5a;
  wire [7:0] s0 = a ^ b;
  wire [7:0] s1 = s0 + 8'd3;
  wire [7:0] s2 = s1 & {b[3:0], a[7:4]};
  wire [7:0] s3 = s2 | s0;
  wire [7:0] s4 = s3 - s1;
  wire [7:0] s5 = {s4[3:0], s2[7:4]};
  wire [7:0] s6 = s5 ^ s3;
  wire [7:0] s7 = n[0] ? s6 : s4;
  wire       p0 = ^s7;
  wire [3:0] p1 = s7[7:4] + s6[3:0];
  reg [7:0] r;
  reg r0;
  reg [3:0] r1;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 4'd1;
    b <= b + 8'd7;
    if (n == 4'd2) a <= 8'h33;
    if (n == 4'd5) a <= {a[7:4], 4'bx1x0};
    if (n == 4'd8) a <= 8'hc4;
    if (n == 4'd11) a <= 8'bzzzzzzzz;
    if (n == 4'd13) a <= 8'h0f;
    r <= s7;
    r0 <= p0;
    r1 <= p1;
  end
  initial begin
    repeat (30) begin
      #10 $display("t=%0t n=%0d a=%b s0=%b s4=%b s7=%b p0=%b p1=%b | %b %b %b", $time, n, a, s0, s4, s7, p0, p1, r, r0, r1);
    end
    $finish;
  end
endmodule
