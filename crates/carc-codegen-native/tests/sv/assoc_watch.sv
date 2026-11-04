// A combinational reader of an associative array element (event-driven: only clocked bodies reach the array
// in the static evaluation) must wake when a clocked body stores to it.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  bit [7:0] mem[bit [31:0]];
  logic [7:0] y;
  logic [7:0] z;
  int cyc = 0;
  always_comb y = mem[32'h10] + 8'd1;
  assign z = mem[32'h20] ^ 8'h0f;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    mem[32'h10] = cyc[7:0] * 8'd3;
    if (cyc > 4) mem[32'h20] = cyc[7:0];
  end
  always @(negedge clk) begin
    $display("%0t: cyc=%0d y=%0d z=%0d", $time, cyc, y, z);
    if (cyc == 9) $finish;
  end
endmodule
