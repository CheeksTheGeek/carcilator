// Several clocked units write disjoint slices of one packed register (an unrolled pipeline: one
// always block per stage, `pipe[i*8 +: 8] <= pipe[(i-1)*8 +: 8]`): each may be skipped when its
// inputs did not change, because a re-run restores only its own bits. A second register is
// written by two blocks over overlapping bits, so those two units must keep running at every edge.
module t;
  reg clk = 0;
  reg en = 0;
  reg [7:0] din = 0;
  reg [31:0] pipe = 0;
  reg [7:0] ov = 0;
  reg [7:0] cnt = 0;
  integer cyc = 0;
  always #5 clk = ~clk;
  genvar i;
  generate
    for (i = 0; i < 4; i = i + 1) begin : st
      if (i == 0) begin : first
        always @(posedge clk) if (en) pipe[7:0] <= din;
      end else begin : rest
        always @(posedge clk) if (en) pipe[i*8 +: 8] <= pipe[(i-1)*8 +: 8];
      end
    end
  endgenerate
  // overlapping writers of `ov`: [5:0] and [7:2]
  always @(posedge clk) ov[5:0] <= ov[5:0] + 6'd1;
  always @(posedge clk) ov[7:2] <= ov[7:2] ^ din[5:0];
  always @(posedge clk) cnt <= cnt + 8'd1;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    if (cyc % 5 == 0) en <= ~en;
    if (cyc % 3 == 0) din <= din + 8'd7;
    if (cyc % 4 == 0) $display("cyc=%0d pipe=%h ov=%h cnt=%h", cyc, pipe, ov, cnt);
    if (cyc == 60) $finish;
  end
endmodule
