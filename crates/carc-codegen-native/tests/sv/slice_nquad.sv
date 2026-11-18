// Slice marks of NARROW four-state variables (lane v10-rwake): `w` (48 bit, one integer plane) and `h` (100 bit, a [u64; 2] plane)
// are each written in three fields by three blocks and read one field each; a reader wakes only when its own field changes
// (value or unknown plane). `sa` turns X in some cycles (an X-only change of a field), `sc` toggles between known values and x,
// `sb` never changes its X-ness. Bits 31:24 of `w` and 79:64 of `h` are never written (X for the whole run). `nz` is a negative
// control: a variable read whole by every reader.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  integer n = 0;
  logic [47:0] w;
  wire [99:0] h;
  logic [7:0] sa, sb, sc;
  logic [7:0] ra, rb, rc, rn;
  logic [15:0] ha, hb, hc, hd;
  logic [47:0] nz;
  logic [47:0] rz1, rz2;
  always @(posedge clk) begin
    n <= n + 1;
    sa <= (n % 6 == 4) ? 8'bx : 8'd7;
    sb <= n * 5;
    sc <= (n % 9 == 3) ? {n[3:0], 4'bx} : n * 3;
  end
  always_comb w[7:0] = sa;
  always_comb w[23:16] = sb;
  always_comb w[47:40] = sc;
  always_comb ra = w[7:0] + 8'd1;
  always_comb rb = w[23:16] ^ 8'h55;
  always_comb rc = w[47:40];
  always_comb rn = w[27:24] | 8'h3;
  assign h[15:0] = {sa, sb};
  assign h[47:32] = {sc, sa ^ sb};
  assign h[99:96] = n[3:0] ^ sc[3:0];
  always_comb ha = h[15:0] + 16'd1;
  always_comb hb = h[47:32] ^ 16'h55aa;
  always_comb hc = {12'b0, h[99:96]};
  always_comb hd = h[71:64] + 16'd3;
  always_comb nz = {sc, sb, sa, sa, sb, sc};
  always_comb rz1 = nz + 48'd1;
  always_comb rz2 = nz ^ 48'hff;
  always @(negedge clk) begin
    $display("%0d ra=%h rb=%h rc=%h rn=%h ha=%h hb=%h hc=%h hd=%h z=%h %h", n, ra, rb, rc, rn, ha, hb, hc, hd, rz1, rz2);
    if (n == 40) $finish;
  end
endmodule
