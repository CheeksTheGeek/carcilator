// A register-file read written as a loop over every index with an equality guard (EL2's BHT_rd_mux):
// `for (j = 0; j < D; j++) if (addr == j) rd = mem[j];`. At most one iteration does anything.
module t;
  reg clk = 0;
  reg [7:0] a0 = 8'd3;
  reg [7:0] a1 = 8'd250;
  reg [255:0][1:0] mem0;
  reg [255:0][1:0] mem1;
  reg [1:0] r0, r1, r2;
  reg [63:0] sum = 0;
  integer cyc = 0;
  always_comb begin
    r0 = '0;
    r1 = '0;
    r2 = '0;
    for (int j = 0; j < 256; j++) begin
      if (a0 == 8'(j)) begin
        r0 = mem0[j];
        r1 = mem1[j];
      end
      if (a1 == 8'(j)) begin
        r2 = mem1[j];
      end
    end
  end
  always #5 clk = ~clk;
  always @(posedge clk) begin
    a0 <= a0 + 8'd37;
    a1 <= a1 + 8'd11;
    cyc <= cyc + 1;
    mem0[cyc[7:0]] <= cyc[1:0] ^ cyc[3:2];
    mem1[cyc[7:0] + 8'd5] <= cyc[2:1];
    sum <= sum * 31 + {58'b0, r0, r1, r2};
    if (cyc == 600) begin
      $display("sum=%h r=%h%h%h", sum, r0, r1, r2);
      $finish;
    end
  end
endmodule
