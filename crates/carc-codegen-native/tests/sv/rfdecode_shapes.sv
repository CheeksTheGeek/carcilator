// v8-xs2: shapes of decoded writes around the register file of rfdecode.sv, each at least 8 long:
//  a  plain `if (i == k) r <= d` with no enable
//  b  two enable conjuncts, `a & b & i == k`
//  c  else-if chain with a repeated constant (the first match wins)
//  d  independent ifs with a repeated constant (both fire, the later write wins)
//  e  the store block writes the compared variable with `=`, so the next test sees the new value
//  f  a store through an array element and a wide (40-bit) index
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] n = 0;
  reg a = 0, b = 0;
  reg [3:0] i = 0;
  reg [39:0] wi = 0;
  reg [3:0] x = 0;
  reg [3:0] da = 0;
  reg [3:0] a0 = 0;
  reg [3:0] a1 = 0;
  reg [3:0] a2 = 0;
  reg [3:0] a3 = 0;
  reg [3:0] a4 = 0;
  reg [3:0] a5 = 0;
  reg [3:0] a6 = 0;
  reg [3:0] a7 = 0;
  reg [3:0] a8 = 0;
  reg [3:0] a9 = 0;
  reg [3:0] a10 = 0;
  reg [3:0] a11 = 0;
  reg [3:0] b0 = 0;
  reg [3:0] b1 = 0;
  reg [3:0] b2 = 0;
  reg [3:0] b3 = 0;
  reg [3:0] b4 = 0;
  reg [3:0] b5 = 0;
  reg [3:0] b6 = 0;
  reg [3:0] b7 = 0;
  reg [3:0] b8 = 0;
  reg [3:0] b9 = 0;
  reg [3:0] b10 = 0;
  reg [3:0] b11 = 0;
  reg [3:0] c0 = 0;
  reg [3:0] c1 = 0;
  reg [3:0] c2 = 0;
  reg [3:0] c3 = 0;
  reg [3:0] c4 = 0;
  reg [3:0] c5 = 0;
  reg [3:0] c6 = 0;
  reg [3:0] c7 = 0;
  reg [3:0] c8 = 0;
  reg [3:0] c9 = 0;
  reg [3:0] c10 = 0;
  reg [3:0] c11 = 0;
  reg [3:0] d0 = 0;
  reg [3:0] d1 = 0;
  reg [3:0] d2 = 0;
  reg [3:0] d3 = 0;
  reg [3:0] d4 = 0;
  reg [3:0] d5 = 0;
  reg [3:0] d6 = 0;
  reg [3:0] d7 = 0;
  reg [3:0] d8 = 0;
  reg [3:0] d9 = 0;
  reg [3:0] d10 = 0;
  reg [3:0] d11 = 0;
  reg [3:0] e0 = 0;
  reg [3:0] e1 = 0;
  reg [3:0] e2 = 0;
  reg [3:0] e3 = 0;
  reg [3:0] e4 = 0;
  reg [3:0] e5 = 0;
  reg [3:0] e6 = 0;
  reg [3:0] e7 = 0;
  reg [3:0] e8 = 0;
  reg [3:0] e9 = 0;
  reg [3:0] e10 = 0;
  reg [3:0] e11 = 0;
  reg [3:0] f0 = 0;
  reg [3:0] f1 = 0;
  reg [3:0] f2 = 0;
  reg [3:0] f3 = 0;
  reg [3:0] f4 = 0;
  reg [3:0] f5 = 0;
  reg [3:0] f6 = 0;
  reg [3:0] f7 = 0;
  reg [3:0] f8 = 0;
  reg [3:0] f9 = 0;
  reg [3:0] f10 = 0;
  reg [3:0] f11 = 0;
  reg [63:0] farr = 0;
  always @(posedge clk) begin
    if (i == 4'h0) a0 <= da;
    if (i == 4'h1) a1 <= da;
    if (i == 4'h2) a2 <= da;
    if (i == 4'h3) a3 <= da;
    if (i == 4'h4) a4 <= da;
    if (i == 4'h5) a5 <= da;
    if (i == 4'h6) a6 <= da;
    if (i == 4'h7) a7 <= da;
    if (i == 4'h8) a8 <= da;
    if (i == 4'h9) a9 <= da;
    if (i == 4'ha) a10 <= da;
    if (i == 4'hb) a11 <= da;
    if (a & b & i == 4'h0) b0 <= da + 4'd1;
    if (a & b & i == 4'h1) b1 <= da + 4'd1;
    if (a & b & i == 4'h2) b2 <= da + 4'd1;
    if (a & b & i == 4'h3) b3 <= da + 4'd1;
    if (a & b & i == 4'h4) b4 <= da + 4'd1;
    if (a & b & i == 4'h5) b5 <= da + 4'd1;
    if (a & b & i == 4'h6) b6 <= da + 4'd1;
    if (a & b & i == 4'h7) b7 <= da + 4'd1;
    if (a & b & i == 4'h8) b8 <= da + 4'd1;
    if (a & b & i == 4'h9) b9 <= da + 4'd1;
    if (a & b & i == 4'ha) b10 <= da + 4'd1;
    if (a & b & i == 4'hb) b11 <= da + 4'd1;
    if (i == 4'h0) c0 <= da;
    else if (i == 4'h1) c1 <= da + 4'd1;
    else if (i == 4'h2) c2 <= da + 4'd2;
    else if (i == 4'h3) c3 <= da + 4'd3;
    else if (i == 4'h4) c4 <= da + 4'd4;
    else if (i == 4'h5) c5 <= da + 4'd5;
    else if (i == 4'h6) c6 <= da + 4'd6;
    else if (i == 4'h7) c7 <= da + 4'd7;
    else if (i == 4'h8) c8 <= da + 4'd8;
    else if (i == 4'h2) c9 <= da + 4'd9;
    else if (i == 4'h9) c10 <= da + 4'd10;
    else if (i == 4'ha) c11 <= da + 4'd11;
    if (a & i == 4'h0) d0 <= da + 4'd0;
    if (a & i == 4'h1) d1 <= da + 4'd1;
    if (a & i == 4'h2) d2 <= da + 4'd2;
    if (a & i == 4'h3) d3 <= da + 4'd3;
    if (a & i == 4'h4) d4 <= da + 4'd4;
    if (a & i == 4'h5) d5 <= da + 4'd5;
    if (a & i == 4'h6) d6 <= da + 4'd6;
    if (a & i == 4'h7) d7 <= da + 4'd7;
    if (a & i == 4'h8) d8 <= da + 4'd8;
    if (a & i == 4'h2) d9 <= da + 4'd9;
    if (a & i == 4'h9) d10 <= da + 4'd10;
    if (a & i == 4'ha) d11 <= da + 4'd11;
    if (x == 4'h0) begin x = x + 4'd1; e0 <= da; end
    if (x == 4'h1) begin x = x + 4'd1; e1 <= da; end
    if (x == 4'h2) begin x = x + 4'd1; e2 <= da; end
    if (x == 4'h3) begin x = x + 4'd1; e3 <= da; end
    if (x == 4'h4) begin x = x + 4'd1; e4 <= da; end
    if (x == 4'h5) begin x = x + 4'd1; e5 <= da; end
    if (x == 4'h6) begin x = x + 4'd1; e6 <= da; end
    if (x == 4'h7) begin x = x + 4'd1; e7 <= da; end
    if (x == 4'h8) begin x = x + 4'd1; e8 <= da; end
    if (x == 4'h9) begin x = x + 4'd1; e9 <= da; end
    if (x == 4'ha) begin x = x + 4'd1; e10 <= da; end
    if (x == 4'hb) begin x = x + 4'd1; e11 <= da; end
    if (wi == 40'h0) begin f0 <= da; farr[0 +: 4] <= da ^ 4'd0; end
    if (wi == 40'h1000000001) begin f1 <= da; farr[4 +: 4] <= da ^ 4'd1; end
    if (wi == 40'h2000000002) begin f2 <= da; farr[8 +: 4] <= da ^ 4'd2; end
    if (wi == 40'h3000000003) begin f3 <= da; farr[12 +: 4] <= da ^ 4'd3; end
    if (wi == 40'h4000000004) begin f4 <= da; farr[16 +: 4] <= da ^ 4'd4; end
    if (wi == 40'h5000000005) begin f5 <= da; farr[20 +: 4] <= da ^ 4'd5; end
    if (wi == 40'h6000000006) begin f6 <= da; farr[24 +: 4] <= da ^ 4'd6; end
    if (wi == 40'h7000000007) begin f7 <= da; farr[28 +: 4] <= da ^ 4'd7; end
    if (wi == 40'h8000000008) begin f8 <= da; farr[32 +: 4] <= da ^ 4'd8; end
    if (wi == 40'h9000000009) begin f9 <= da; farr[36 +: 4] <= da ^ 4'd9; end
    if (wi == 40'ha00000000a) begin f10 <= da; farr[40 +: 4] <= da ^ 4'd10; end
    if (wi == 40'hb00000000b) begin f11 <= da; farr[44 +: 4] <= da ^ 4'd11; end
    n <= n + 1;
    a <= n[0] | n[3];
    b <= n[1] | n[4];
    i <= (i * 4'd5 + 4'd3) ^ n[2:0];
    da <= da + 4'd3 + n[5:4];
    wi <= (n[3:0] < 4'd12) ? {36'd0, n[3:0]} * 40'h1000000001 : 40'd99;
    x <= n[3:0];
  end
  always @(posedge clk) begin
    if (n == 8'd200) begin

      $display("a: %h %h %h %h %h %h %h %h %h %h %h %h", a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11);
      $display("b: %h %h %h %h %h %h %h %h %h %h %h %h", b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11);
      $display("c: %h %h %h %h %h %h %h %h %h %h %h %h", c0, c1, c2, c3, c4, c5, c6, c7, c8, c9, c10, c11);
      $display("d: %h %h %h %h %h %h %h %h %h %h %h %h", d0, d1, d2, d3, d4, d5, d6, d7, d8, d9, d10, d11);
      $display("e: %h %h %h %h %h %h %h %h %h %h %h %h", e0, e1, e2, e3, e4, e5, e6, e7, e8, e9, e10, e11);
      $display("f: %h %h %h %h %h %h %h %h %h %h %h %h", f0, f1, f2, f3, f4, f5, f6, f7, f8, f9, f10, f11);
      $display("farr: %h", farr);
      $finish;
    end
  end
endmodule
