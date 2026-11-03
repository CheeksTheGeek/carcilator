// The valid/ready handshake of handshake_loop.sv in one module (a flattened design takes the
// activity-driven evaluation): a combinational cycle (full -> ovalid -> wen -> bypass -> o_rdy ->
// i_rdy -> full) that only exists while the one-entry FIFO is empty. Structurally cyclic,
// logically acyclic, stateless: one fixed point for every input.
module t;
  reg clk = 0;
  reg rst_n = 0;
  reg [1:0] v;
  reg oready, ren;
  reg vld;
  wire full, wen, bypass, o_vld, i_rdy, g, ovalid, o_rdy, i_vld;
  wire [1:0] rdy;
  wire empty = ~o_vld;
  assign ovalid = (|v) & ~full;
  assign wen = ovalid & oready;
  assign bypass = empty & wen & ren;
  assign i_vld = wen & ~bypass;
  assign o_rdy = ren & ~bypass;
  assign i_rdy = ~vld | o_rdy;
  assign o_vld = vld;
  assign full = ~i_rdy;
  assign g = oready & ~full;
  assign rdy[0] = g;
  assign rdy[1] = g;
  always @(posedge clk or negedge rst_n)
    if (!rst_n) vld <= 1'b0;
    else if (i_vld & i_rdy) vld <= 1'b1;
    else if (vld & o_rdy) vld <= 1'b0;
  reg [31:0] lfsr = 32'hace1;
  reg [31:0] sum = 0;
  integer cyc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    cyc <= cyc + 1;
    if (cyc == 2) rst_n <= 1;
    sum <= sum * 31 + {28'b0, rdy, ovalid, vld};
    if (cyc == 300) begin
      $display("sum=%h", sum);
      $finish;
    end
  end
  // inputs change away from the clock edge
  always @(negedge clk) begin
    v <= lfsr[1:0];
    oready <= lfsr[2];
    ren <= lfsr[3];
  end
endmodule
