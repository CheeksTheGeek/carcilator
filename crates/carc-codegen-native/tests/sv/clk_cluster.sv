// Twenty clocked units of one group (a register file written under enables), a second domain, and
// two units that chain through a blocking write: with `CARC_CLCLK` the units of a group share
// dispatch bits, and the result must not change.
module t;
  reg clk = 0;
  reg [19:0] we = 0;
  reg [31:0] din = 0;
  reg [31:0] r [0:19];
  reg [31:0] lfsr = 32'hace1;
  reg [31:0] sum = 0;
  reg [31:0] tmp = 0, acc = 0;
  reg [3:0] slow = 0;
  integer cyc = 0;
  always #5 clk = ~clk;
  genvar i;
  generate
    for (i = 0; i < 20; i = i + 1) begin : g
      reg [31:0] q = 0;
      always @(posedge clk) if (we[i]) q <= din + i;
    end
  endgenerate
  // a blocking write read by a later unit of the same group
  always @(posedge clk) tmp = lfsr ^ {slow, 28'd0};
  always @(posedge clk) acc <= acc + tmp;
  always @(posedge clk) if (cyc % 5 == 0) slow <= slow + 1;
  always @(posedge clk) begin
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    we <= lfsr[19:0];
    din <= {lfsr[15:0], lfsr[31:16]};
    cyc <= cyc + 1;
    sum <= sum * 31 + g[0].q + g[3].q + g[7].q + g[12].q + g[19].q + acc;
    if (cyc == 200) begin
      $display("sum=%h acc=%h", sum, acc);
      $finish;
    end
  end
endmodule
