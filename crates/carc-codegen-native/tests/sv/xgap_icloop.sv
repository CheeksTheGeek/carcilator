// A loop of partial `|=` writes at computed offsets into a 284-bit variable (the shape of the I-cache read-data
// assembly of VeeR-EL2, `wb_dout_way_pre`): every statement replicates a 1-bit compare 71 times and ORs a 71-bit
// slice into the variable at i*142 and i*142+71. The data carries X in some bits (never reset), so the unit runs its
// four-state body; one write of each pair straddles a 64-bit limb boundary. Checks `{71{b}}` of a known, an X and a
// Z bit and the partial writes.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [1:0] sel;
  reg [1:0][1:0][70:0] data;
  reg [1:0][141:0] pre;
  reg [283:0] flat;
  reg [70:0] acc;
  reg bx;
  integer cyc = 0;
  always_comb begin
    pre = '0;
    for (int i = 0; i < 2; i++)
      for (int j = 0; j < 2; j++) begin
        pre[i][70:0] |= {71{sel[0] == j[0]}} & data[i][j];
        pre[i][141:71] |= {71{sel[0] == (j[0] ^ 1'b1)}} & data[i][j];
      end
  end
  always_comb flat = pre;
  wire [70:0] zrep = {71{bx}};
  wire [6:0] pat = {bx, 1'b1, 1'b0, 1'bz, 1'b1, bx, 1'b0};
  wire [286:0] prep = {41{pat}};
  always @(posedge clk) begin
    cyc <= cyc + 1;
    sel <= sel + 2'd1;
    // the lower half of data stays known, bit 3 of every slice is X on some cycles
    data[0][0] <= {data[0][0][69:0], data[0][0][70] ^ cyc[0]} + 71'd3;
    data[0][1] <= {data[0][1][69:0], data[0][1][70]} ^ {71{cyc[1]}};
    data[1][0] <= (cyc[2] ? {71{1'bx}} : data[1][0]) + 71'd5;
    data[1][1] <= {data[1][1][68:0], 2'b10} ^ data[0][0];
    acc <= acc ^ flat[70:0] ^ flat[212:142] ^ flat[283:213];
    bx <= cyc[3] ? 1'bx : cyc[0];
    if (cyc < 40)
      $display("%0d pre=%b acc=%b zrep=%b prep=%b", cyc, pre, acc, zrep, prep);
    if (cyc == 40) $finish;
  end
  initial begin
    sel = 0;
    data[0][0] = 71'h12345678_9abcdef0_1;
    data[0][1] = 71'h0f0f0f0f_f0f0f0f0_5;
    data[1][0] = 71'h1;
    data[1][1] = 71'h7fffffff_ffffffff_f;
    acc = 0;
  end
endmodule
