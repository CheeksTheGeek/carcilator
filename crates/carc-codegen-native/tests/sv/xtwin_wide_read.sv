// A 1024-bit variable a combinational unit reads in a loop (the shape of the branch-history bank read of VeeR-EL2: a
// 2048-bit table, 256 iterations, a 2-bit select per iteration). The two-state emitter reads such a variable in place
// (`w_get(&s.v.., ..)`); the fast body of a four-state unit read it through a by-value copy of the whole variable per
// read (128 bytes per select). The table is X in some cycles, so the four-state body runs as well; the selects at a
// run-time index and one partly outside the vector read X (LRM 11.5.1).
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [1023:0] tbl;
  reg [7:0] idx;
  reg [3:0] hit;
  reg [1:0] odd;
  reg [2:0] far;
  integer cyc = 0;
  always_comb begin
    hit = '0;
    odd = '0;
    for (int i = 0; i < 256; i++) begin
      if (tbl[i*2 +: 2] == idx[1:0]) hit[0] = ~hit[0];
      if (tbl[i*2 +: 2] == 2'b10) hit[1] = ~hit[1];
      if (idx == i[7:0]) begin
        hit[3:2] = tbl[i*2 +: 2];
        odd = tbl[i*4 +: 2];
      end
    end
  end
  always_comb far = tbl[{idx[2:0], 7'b0} +: 3];
  always @(posedge clk) begin
    cyc <= cyc + 1;
    idx <= idx + 8'd7;
    tbl <= {tbl[1022:0], tbl[1023] ^ cyc[0] ^ cyc[2]};
    if (cyc == 3) tbl[200:192] <= 9'bx_zzxx_0101;
    if (cyc == 17) tbl <= {1024{1'b1}};
    if (cyc < 60) $display("%0d idx=%h hit=%b odd=%b far=%b", cyc, idx, hit, odd, far);
    if (cyc == 60) $finish;
  end
endmodule
