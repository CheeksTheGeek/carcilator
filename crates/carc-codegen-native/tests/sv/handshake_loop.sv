// A valid/ready handshake whose combinational cycle (full -> ovalid -> wen -> bypass -> o_rdy ->
// i_rdy -> full) only exists while the one-entry FIFO is empty: structurally cyclic, logically
// acyclic. The static schedule keeps it as one settle loop; the result must equal the interpreter.
module stage (
    input clk,
    input rst_n,
    input i_vld,
    output i_rdy,
    output o_vld,
    input o_rdy
);
  reg vld;
  assign i_rdy = ~vld | o_rdy;
  assign o_vld = vld;
  always @(posedge clk or negedge rst_n)
    if (!rst_n) vld <= 1'b0;
    else if (i_vld & i_rdy) vld <= 1'b1;
    else if (vld & o_rdy) vld <= 1'b0;
endmodule

// drives a two-bit ready from one place through a concatenation lvalue
module fanout2 (
    input g,
    output a,
    output b
);
  assign a = g;
  assign b = g;
endmodule

module arb (
    input clk,
    input rst_n,
    input [1:0] v,
    input oready,
    input ren,
    output [1:0] rdy,
    output ovalid
);
  wire full, wen, bypass, o_vld, i_rdy, g;
  wire empty = ~o_vld;
  assign ovalid = (|v) & ~full;
  assign wen = ovalid & oready;
  assign bypass = empty & wen & ren;
  stage u_stage (
      .clk(clk),
      .rst_n(rst_n),
      .i_vld(wen & ~bypass),
      .i_rdy(i_rdy),
      .o_vld(o_vld),
      .o_rdy(ren & ~bypass)
  );
  assign full = ~i_rdy;
  assign g = oready & ~full;
  fanout2 u_fan (
      .g(g),
      .a(rdy[0]),
      .b(rdy[1])
  );
endmodule

module t;
  reg clk = 0;
  reg rst_n = 0;
  reg [1:0] v;
  reg oready, ren;
  wire [1:0] rdy;
  wire ovalid;
  reg [31:0] lfsr = 32'hace1;
  reg [31:0] sum = 0;
  integer cyc = 0;
  arb dut (
      .clk(clk),
      .rst_n(rst_n),
      .v(v),
      .oready(oready),
      .ren(ren),
      .rdy(rdy),
      .ovalid(ovalid)
  );
  always #5 clk = ~clk;
  always @(posedge clk) begin
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    cyc <= cyc + 1;
    if (cyc == 2) rst_n <= 1;
    sum <= sum * 31 + {28'b0, rdy, ovalid, dut.u_stage.vld};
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
