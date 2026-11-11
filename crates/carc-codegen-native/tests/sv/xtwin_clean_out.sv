// Outputs of a cluster whose stores are partial or conditional (no whole store on every path): the cluster's fast branch
// must clear their unknown bits when it stores known bits. `part` is stored bit by bit in a loop, `q` only when `en`, `m`
// through a run-time byte lane; none of them is read by the cluster that stores it. They hold X from the start (LRM 6.8), the inputs become known first, then X again (`bad`),
// then known again, so the X-present bits of the outputs go on and off while the inputs are known.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] d;
  reg [3:0] sel;
  reg en;
  reg [1:0] lane;
  reg [7:0] part;
  reg [7:0] q;
  reg [31:0] m;
  reg [7:0] acc;
  integer cyc = 0;
  always_comb begin
    for (int i = 0; i < 8; i++) part[i] = d[i] ^ sel[i % 4];
  end
  always @* begin
    if (en) q = d ^ {sel, sel};
  end
  always_comb begin
    m = 32'hffff_ffff;
    m[lane*8 +: 8] = d ^ {4'h5, sel};
  end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    if (cyc >= 2) begin
      d <= (cyc == 2) ? 8'h5a : (cyc == 9) ? 8'bx1x01x10 : (cyc == 11) ? 8'hc3 : d + 8'd37;
      sel <= (cyc == 2) ? 4'h3 : sel + 4'd3;
      en <= cyc[1] | cyc[2];
      lane <= cyc[3:2];
    end
    acc <= acc ^ part ^ q ^ m[7:0];
    if (cyc < 40) $display("%0d d=%b part=%b en=%b q=%b lane=%0d m=%b acc=%b", cyc, d, part, en, q, lane, m, acc);
    if (cyc == 40) $finish;
  end
endmodule
