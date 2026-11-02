// A testbench RAM model of the RTLMeter cores (E203 sirv_sim_ram) in one module: byte-lane writers
// of one array (one clocked block per lane, a dynamic address), an X-compare on the read data and
// a one-shot `initial` that loads the array. All of it is static.
module tb;
  localparam DW = 16, MW = 2, DP = 16;
  reg clk = 0;
  reg [DW-1:0] din = 0;
  reg [3:0] addr = 0;
  reg cs = 0, we = 0;
  reg [MW-1:0] wem = 0;
  wire [DW-1:0] dout;
  reg [DW-1:0] mem_r [0:DP-1];
  reg [3:0] addr_r;
  wire ren = cs & ~we;
  wire [MW-1:0] wen = {MW{cs & we}} & wem;
  integer i, j;
  always #5 clk = ~clk;
  always @(posedge clk) if (ren) addr_r <= addr;
  genvar g;
  generate for (g = 0; g < MW; g = g + 1) begin : lane
    always @(posedge clk) if (wen[g]) mem_r[addr][8*g+7:8*g] <= din[8*g+7:8*g];
  end endgenerate
  wire [DW-1:0] dout_pre = mem_r[addr_r];
  generate for (g = 0; g < DW; g = g + 1) begin : fx
    assign dout[g] = (dout_pre[g] === 1'bx) ? 1'b0 : dout_pre[g];
  end endgenerate
  initial begin
    for (j = 0; j < DP; j = j + 1) mem_r[j] = 16'h1100 + j * 16'h0303;
  end
  initial begin
    repeat (2) @(posedge clk);
    for (i = 0; i < 16; i = i + 1) begin
      cs = 1; we = 0; addr = i[3:0]; @(posedge clk); #1 $display("rd %0d %h", i, dout);
    end
    cs = 1; we = 1; addr = 4'd3; din = 16'hA55A; wem = 2'b01; @(posedge clk);
    addr = 4'd4; din = 16'hBEEF; wem = 2'b10; @(posedge clk);
    addr = 4'd5; din = 16'hC0DE; wem = 2'b11; @(posedge clk);
    we = 0;
    for (i = 3; i < 7; i = i + 1) begin
      addr = i[3:0]; @(posedge clk); #1 $display("lane %0d %h", i, dout);
    end
    $finish;
  end
endmodule
