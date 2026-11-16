// LRM 6.8 / 23.3.3: a never-written `output reg` / `output logic` is an x variable, and the net it drives reads x, not z.
module mem(input logic clk, input logic arvalid, output logic rvalid, output reg pend,
           output logic [7:0] rid, output logic [99:0] wide, output reg late, input logic rready);
  always @(posedge clk) begin #1 late <= 1'b1; end
  always @(posedge clk) begin
    if (arvalid) rvalid <= 1'b1;
  end
endmodule
module dut(input clk, input rvalid, output logic ar);
  logic p1 = 0;
  always @(posedge clk) begin p1 <= rvalid ? 1'b1 : 1'b0; end
  assign ar = 1'b0;
endmodule
module tb;
  logic clk = 0;
  wire rv, pend, ar;
  wire [7:0] rid;
  wire [99:0] wide;
  wire late;
  mem m(.clk(clk), .arvalid(ar), .rvalid(rv), .pend(pend), .rid(rid), .wide(wide), .late(late), .rready(1'b1));
  dut d(.clk(clk), .rvalid(rv), .ar(ar));
  always #5 clk = ~clk;
  initial begin
    #3 $display("rv=%b pend=%b rid=%b wide=%b late=%b", rv, pend, rid, wide, late);
    #10 $display("late=%b", late);
    #20 $finish;
  end
endmodule
