// N gated-clock cells, each its own trigger source and clocked group; the select moves every 64
// cycles so only about N/4096 cells fire per period. The outputs are folded through a chain.
module gcell #(parameter ID = 0) (input clk, input [11:0] sel, input [7:0] d, input [7:0] qi, output [7:0] qo);
  wire en = (sel == ID % 4096);
  wire gclk = clk & en;
  reg [7:0] r = 0;
  always @(posedge gclk) r <= r + d + ID[7:0];
  assign qo = qi ^ r;
endmodule
module tb;
  reg clk = 0;
  reg [11:0] sel = 0;
  reg [7:0] d = 1;
  genvar i;
  for (i = 0; i < `NG; i = i + 1) begin : g
    wire [7:0] o;
    if (i == 0) begin : f
      gcell #(.ID(i)) c(.clk(clk), .sel(sel), .d(d), .qi(8'd0), .qo(o));
    end else begin : f
      gcell #(.ID(i)) c(.clk(clk), .sel(sel), .d(d), .qi(g[i-1].o), .qo(o));
    end
  end
  always #5 clk = ~clk;
  integer k; reg [63:0] acc = 0;
  initial begin
    for (k = 0; k < `NCYC; k = k + 1) begin
      @(negedge clk);
      d = d * 5 + 3;
      if (k % 64 == 0) sel = (sel * 37 + 11) % 4096;
      @(posedge clk); #1;
      acc = acc * 6364136223846793005 + g[`NG-1].o;
    end
    $display("acc=%h", acc);
    $finish;
  end
endmodule
