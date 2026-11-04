// Variable and constant part-selects of 1..128 bits of a 300-bit register, every position of
// each width reached, compared against the interpreter.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [299:0] v;
  reg [8:0] off;
  reg [127:0] acc;
  reg [299:0] u;
  reg [6:0] a7, a1;
  reg [63:0] a64;
  reg [70:0] a71;
  reg [99:0] a100;
  reg [127:0] a128, a65;
  integer cyc = 0;
  always @* begin
    a7 = '0; a64 = '0; a71 = '0; a100 = '0; a128 = '0; a65 = '0; a1 = '0;
    if (off < 9'd293) a7 = v[off +: 7];
    if (off < 9'd299) a1[0] = v[off +: 1];
    if (off < 9'd237) a64 = v[off +: 64];
    if (off < 9'd230) a71 = v[off +: 71];
    if (off < 9'd201) a100 = v[off +: 100];
    if (off < 9'd173) a128 = v[off +: 128];
    if (off < 9'd236) a65 = v[off +: 65];
  end
  always @(posedge clk) begin
    if (cyc == 0) v <= {10{30'h2a5a5a5a}} ^ {9'd0, 291'h1234567};
    else v <= {v[298:0], v[299] ^ v[250] ^ v[7] ^ v[0]};
    off <= (off * 9'd37 + 9'd11 + cyc[8:0]) % 9'd300;
    acc <= {acc[111:0], 16'(a7 ^ a1)} ^ a64 ^ a71 ^ a100 ^ a128 ^ a65 ^ v[200 +: 127] ^ v[299:172] ^ v[13 +: 100];
    begin
      automatic logic [299:0] t = v;
      if (off < 9'd293) t[off +: 7] = a7 ^ 7'h55;
      if (off < 9'd237) t[off +: 64] = t[off +: 64] ^ a64;
      if (off < 9'd230) t[off +: 71] = a71 + 71'd5;
      if (off < 9'd201) t[off +: 100] = a100 ^ {50{2'b10}};
      if (off < 9'd173) t[off +: 128] = a128 + t[off +: 128];
      if (off < 9'd299) t[off +: 1] = ~a1[0];
      t[130 +: 100] = t[20 +: 100] ^ 100'h123456789abcdef;
      t[299 -: 70] = t[0 +: 70];
      u <= t;
    end
    cyc <= cyc + 1;
    if (cyc == 2000) begin
      $display("acc=%h v=%h u=%h", acc, v, u);
      $finish;
    end
  end
endmodule
