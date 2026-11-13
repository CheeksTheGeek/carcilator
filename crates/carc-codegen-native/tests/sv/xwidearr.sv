// Arrays of wide four-state elements (65 to 300 bits) that an `initial` loop zeroes and a clocked unit reads and writes with a
// run-time index, as the cache RAMs of OpenPiton do (lane v9-arrwk): they are native fields (the clocked unit is static), the
// `initial` loop reaching the elements as limb fields; stores of X and Z bits, partial-mask writes, reads before any write.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [131:0] c1 [0:63];
  reg [64:0]  c2 [0:31];
  reg [299:0] c3 [0:15];
  reg [131:0] d1;
  reg [64:0]  d2;
  reg [299:0] d3;
  integer i;
  reg [31:0] n = 0;
  reg [5:0] a1 = 0;
  reg we = 0;
  reg [131:0] din1, bw1;
  reg [299:0] din3;
  initial begin
    for (i = 0; i < 64; i = i + 1) c1[i] = 0;
    for (i = 0; i < 32; i = i + 1) c2[i] = 0;
    for (i = 0; i < 16; i = i + 1) c3[i] = 0;
  end
  // stimulus
  always @(posedge clk) begin
    n <= n + 1;
    a1 <= 6'(n * 5);
    we <= (n % 3) != 0;
    din1 <= {n[7:0], {4{n[15:0]}}, 52'h123456789abcd} ^ ((n % 17 == 0) ? {132{1'bx}} : 132'd0);
    bw1 <= (n % 4 == 0) ? {132{1'b1}} : {66{2'b10}};
    din3 <= {3'b101, {9{n, 1'b1}}} | ((n % 23 == 0) ? {300{1'bz}} : 300'd0);
  end
  always @(posedge clk) begin
    if (we) c1[a1] <= (din1 & bw1) | (c1[a1] & ~bw1);
    else d1 <= c1[a1];
  end
  always @(posedge clk) begin
    if (we) c2[a1[4:0]] <= c2[a1[4:0]] + {59'd0, a1};
    else d2 <= c2[a1[4:0]];
  end
  always @(posedge clk) begin
    if (we) c3[a1[3:0]] <= din3;
    else d3 <= c3[a1[3:0]];
  end
  reg [63:0] acc = 0;
  always @(posedge clk) begin
    acc <= acc ^ d1[63:0] ^ d2[63:0] ^ d3[63:0];
    if (n % 100 == 99) $display("%0t n=%0d acc=%h d1=%h d2=%h", $time, n, acc, d1, d2);
  end
  initial begin
    #3000;
    $display("final d3=%h", d3);
    $finish;
  end
endmodule
