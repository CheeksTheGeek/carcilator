// Large four-state arrays start as X (lane v9-c906: `carcilator_rt::native::filled_vec`, a zeroed allocation and a slice fill
// instead of `vec![0xff00u16; N]`): an element that was never written reads X, a written one its value, in a byte array, a
// 16-bit array and a 32-bit array of more elements than the inline-array limit, the first and the last element included.
module tb;
  reg clk = 0;
  always #1 clk = ~clk;
  reg [7:0]  b8  [0:300000];
  reg [15:0] w16 [0:140000];
  reg [31:0] d32 [0:70000];
  reg [19:0] a;
  reg [7:0]  r8;
  reg [15:0] r16;
  reg [31:0] r32;
  integer n = 0;
  always @(posedge clk) begin
    n <= n + 1;
    case (n)
      0: begin b8[0] <= 8'h11; b8[300000] <= 8'h22; w16[1] <= 16'h3344; d32[70000] <= 32'h55667788; end
      1: begin b8[5] <= 8'hz1; w16[140000] <= 16'hx0x0; d32[0] <= 32'h0; end
    endcase
    a <= (n % 6 == 0) ? 20'd0 : (n % 6 == 1) ? 20'd5 : (n % 6 == 2) ? 20'd300000 : (n % 6 == 3) ? 20'd70000 : (n % 6 == 4) ? 20'd1 : 20'd140000;
    r8  <= b8[a];
    r16 <= w16[a[17:0] % 140001];
    r32 <= d32[a[16:0] % 70001];
    if (n >= 4) $display("n=%0d a=%0d r8=%b r16=%b r32=%b", n, a, r8, r16, r32);
    if (n == 20) $finish;
  end
endmodule
