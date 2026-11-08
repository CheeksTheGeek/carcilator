// v8-xs3: a clocked unit with non-blocking stores to several variables that comb logic reads. The
// generated wrapper of the unit compares each output before and after the call; with several outputs
// it keeps one flag per set of equal marks and one test for "nothing changed". Some outputs change
// every cycle, some rarely, some never, so both the skipped and the marking path run.
module unitany(input clock, input [7:0] din, output [31:0] q, output [7:0] z);
  reg [7:0] a, b, c, d, e, f, g, h;
  reg [7:0] hold;
  always @(posedge clock) begin
    a <= din;
    b <= din ^ 8'h5a;
    if (din > 8'd200) c <= din;
    d <= 8'h11;
    if (din[0]) e <= e + 8'd1;
    f <= din + c;
    g <= hold;
    h <= din & 8'h0f;
    if (din == 8'd77) hold <= din;
  end
  // a second unit (the other clock edge) reads the outputs: the unit's wrapper marks it
  reg [7:0] ra, rb, rc, rd, re, rf, rg, rh;
  always @(negedge clock) begin
    ra <= a; rb <= b; rc <= c; rd <= d; re <= e; rf <= f; rg <= g; rh <= h;
  end
  wire [7:0] x1 = ra + rb;
  wire [7:0] x2 = rc ^ rd;
  wire [7:0] x3 = re | rf;
  wire [7:0] x4 = rg - rh;
  assign q = {x4, x3, x2, x1};
  assign z = x1 ^ x2 ^ x3 ^ x4;
endmodule

module top;
  reg clock = 0;
  always #5 clock = ~clock;
  reg [7:0] din = 0;
  wire [31:0] q;
  wire [7:0] z;
  reg [15:0] n = 0;
  reg [31:0] acc = 0;
  unitany u(.clock(clock), .din(din), .q(q), .z(z));
  always @(posedge clock) begin
    n <= n + 1;
    din <= (n % 7 == 0) ? 8'd77 : (n % 5 == 0) ? 8'd250 : (n % 3 == 0) ? n[7:0] * 8'd13 : din;
    if (n == 16'd400) begin
      $display("acc=%0d", acc);
      $finish;
    end
  end
  always @(negedge clock) acc <= acc * 31 + q + z;
endmodule
