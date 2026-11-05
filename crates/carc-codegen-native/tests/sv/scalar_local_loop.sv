// BlackParrot's DRAM model: dynamic always_ff threads (an associative array) with a `for (int i ...)` loop
// variable. The loop variable is a plain `u32` local in the generated process, not a `BitVec`.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] mem [int];
  logic [15:0][7:0] wdata, rdata;
  logic [24:0] waddr, raddr;
  logic we, re;
  int unsigned cyc = 0;
  logic [63:0] sum = 0;
  always_ff @(posedge clk)
    for (int i = 0; i < 16; i++)
      if (we) mem[waddr+i] = wdata[i];
  always_ff @(posedge clk)
    for (int i = 0; i < 16; i++)
      if (re) rdata[i] <= mem.exists(raddr+i) ? mem[raddr+i] : '0;
  always_ff @(posedge clk) begin
    cyc <= cyc + 1;
    we <= (cyc % 64) == 3;
    re <= (cyc % 64) == 40;
    waddr <= (cyc >> 6) << 4;
    raddr <= ((cyc >> 6) << 4) + ((cyc & 64) ? 16 : 0);
    sum <= sum + {rdata[0], rdata[5]} + (re ? 1 : 0);
    wdata <= {wdata[14:0], cyc[7:0]};
  end
  initial begin
    wait (cyc == 2000);
    $display("rdata=%h cyc=%0d sum=%h", rdata, cyc, sum);
    $finish;
  end
endmodule
