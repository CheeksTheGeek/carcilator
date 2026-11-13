// Z-free identities (lane v9-xsched2): `a | 0`, `a ^ 0` and `a & 1..1` are copies of `a` in four-state only when `a` is never z
// (a z bit comes out as x). `p` and `q` are variables fed from numbers, x and a shifted/muxed/concatenated mix of them (never z),
// `w` is a wire driven by one assignment of such a value; `zv`, `zm`, `zs` and `zn` can hold z (a literal z, a conditional arm,
// a shift of it, a net driven through a conditional with a z arm). Their identity copies must keep their z -> x conversion.
module tb;
  bit clk = 0;
  always #5 clk = ~clk;
  reg [3:0] p = 4'h3, q = 0;
  reg [3:0] zv = 0, zm = 0, zs = 0;
  reg [1:0] sel = 0;
  wire [3:0] w = (p ^ q) + 4'd1;
  wire [3:0] zn = sel[0] ? p : 4'bzzzz;
  wire [3:0] pz0 = p | 4'b0000;
  wire [3:0] pz1 = q ^ 4'b0000;
  wire [3:0] pz2 = w & 4'b1111;
  wire [3:0] pz3 = pz0 | 4'b0000;
  wire [3:0] zz0 = zv | 4'b0000;
  wire [3:0] zz1 = zm ^ 4'b0000;
  wire [3:0] zz2 = zs & 4'b1111;
  wire [3:0] zz3 = zn | 4'b0000;
  reg [3:0] r0, r1, r2, r3, s0, s1, s2, s3;
  integer cyc = 0;
  always @(posedge clk) begin
    r0 <= pz0; r1 <= pz1; r2 <= pz2; r3 <= pz3;
    s0 <= zz0; s1 <= zz1; s2 <= zz2; s3 <= zz3;
  end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    p <= p + 4'd5;
    q <= (cyc % 3 == 0) ? 4'bx01x : {q[2:0], p[3]};
    zv <= (cyc % 4 == 1) ? 4'bz10z : cyc[3:0];
    zm <= (cyc % 5 == 2) ? 4'bzzzz : 4'b1010 + cyc[3:0];
    zs <= (cyc % 4 == 3) ? (4'b1z0z << 0) : 4'b0110;
    sel <= sel + 1;
    $display("%0d p=%b q=%b w=%b zv=%b zm=%b zs=%b zn=%b r=%b %b %b %b s=%b %b %b %b", cyc, p, q, w, zv, zm, zs, zn, r0, r1, r2, r3, s0, s1, s2, s3);
    if (cyc == 24) $finish;
  end
endmodule
