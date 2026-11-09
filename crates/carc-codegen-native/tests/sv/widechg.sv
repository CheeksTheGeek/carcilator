// v8-widechg: a 300-bit bus written one field per assign, copied as a whole, read by field, and a 200-bit
// combinational loop that settles by the value cutoff (its output keeps the snapshot compare).
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] n = 0;
  reg [63:0] sd = 64'h0123456789abcdef;
  logic [299:0] bus;
  logic [299:0] cp;
  logic [63:0] r0, r1;
  assign bus[63:0]    = sd ^ {8{n}};
  assign bus[127:64]  = sd;
  assign bus[191:128] = {sd[31:0], n, n, n, n};
  assign bus[299:192] = {sd[43:0], sd[63:0] ^ {8{n}}};
  assign cp = bus;
  assign r0 = cp[63:0] + cp[191:128];
  assign r1 = cp[127:64] ^ cp[299:236];
  logic [199:0] lp;
  wire [199:0] ma = {200{n[0]}};
  wire [199:0] mb = {200{n[1]}};
  assign lp[99:0]    = ma[99:0] | (lp[199:100] & mb[99:0]);
  assign lp[199:100] = lp[99:0];
  reg [63:0] acc = 0;
  always @(posedge clk) begin
    n <= n + 1;
    acc <= acc ^ r0 ^ r1 ^ lp[63:0] ^ lp[199:136];
    if (n == 8'd100) begin
      $display("acc=%h cp=%h lp=%h", acc, cp, lp);
      $finish;
    end
  end
endmodule
