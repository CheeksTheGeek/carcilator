// Four-state `integer` counters of constant-bound loops (VX_shift_register: `for (integer j = 1; j < DEPTH; ++j)` over a clocked
// array): the counter starts as X but every read is after the write that initialises it, so it is known and inside the bound at
// each select, and the unit may take its fast body. Equal to the interpreter; X where the data is X.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [3:0] [4:0] entries;
  reg [4:0] din;
  reg [3:0] hit;
  reg [3:0] r2;
  reg en, rst;
  integer cyc = 0;
  always @(posedge clk) begin
    for (integer i = 0; i < 5; i = i + 1) begin
      if (rst && i >= 4) begin
        for (integer j = 0; j < 4; ++j) entries[j][i] <= 1'b0;
      end else if (en) begin
        for (integer j = 1; j < 4; ++j) entries[j][i] <= entries[j-1][i];
        entries[0][i] <= din[i];
      end
    end
  end
  always_comb begin
    integer k;
    r2 = 4'd0;
    for (k = 0; k < 4; k = k + 1) r2[k] = entries[k][0];
  end
  always_comb for (integer j = 0; j < 4; j++) hit[j] = entries[j][4];
  always @(posedge clk) begin
    cyc <= cyc + 1;
    en <= (cyc % 3) != 0;
    rst <= cyc == 2;
    din <= (cyc == 9) ? 5'bx1x01 : {din[3:0], din[4] ^ din[1]};
    if (cyc < 24) $display("%0d e=%b r2=%b hit=%b", cyc, entries, r2, hit);
    if (cyc == 24) $finish;
  end
  initial begin din = 5'b10110; en = 1; rst = 0; end
endmodule
