// An associative-array memory model (`bit [7:0] mem[bit [31:0]]`, the RTLMeter AXI slave) written and
// read by clocked bodies, preloaded and inspected by event-driven code: the clocked bodies run in
// the static evaluation, sharing the array's kernel cell with the event-driven side.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  bit [7:0] mem[bit [31:0]];
  bit [31:0] waddr = 0;
  bit [31:0] raddr = 0;
  logic [31:0] rdata = 0;
  int cyc = 0;
  int sum = 0;
  initial begin
    mem[32'h10] = 8'h5a;
    mem[32'hffff_fff0] = 8'h77;
    mem[32'h3] = 8'h09;
  end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    waddr = {cyc[27:0], 4'h0} + 32'd3;
    mem[waddr] = cyc[7:0] ^ 8'h3c;
    mem[waddr + 1] = cyc[7:0] + 8'd1;
    raddr = (cyc % 7 == 0) ? 32'hffff_fff0 : {cyc[27:0], 4'h0} + 32'd4;
    rdata <= {mem[raddr + 3], mem[raddr + 2], mem[raddr + 1], mem[raddr]};
    sum <= sum + int'(mem[32'h10]);
  end
  // a negedge reader of the same array (opposite edge: ordered after the writer by the clock)
  always @(negedge clk) begin
    if (cyc == 30) $display("%0t: mem[10]=%h mem[3]=%h rdata=%h sum=%0d", $time, mem[32'h10], mem[32'h3], rdata, sum);
    if (cyc == 40) begin
      $display("%0t: mem[33]=%h mem[34]=%h mem[ffff_fff0]=%h", $time, mem[32'h33], mem[32'h34], mem[32'hffff_fff0]);
      $finish;
    end
  end
endmodule
