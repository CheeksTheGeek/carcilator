module reg_w #(parameter int W = 4) (input logic clk, input logic [W-1:0] d, output logic [W-1:0] q);
  always @(posedge clk) q <= d;
endmodule

module top;
  logic clk = 0;
  logic [7:0] d8 = 8'hA5;
  logic [15:0] d16 = 16'hBEEF;
  logic [7:0] q8;
  logic [15:0] q16;
  reg_w #(8) u8 (.clk, .d(d8), .q(q8));
  reg_w #(16) u16 (.clk, .d(d16), .q(q16));
  reg_w #(8) u8b (.clk, .d(d8), .q());
  initial forever #5 clk = ~clk;
  initial begin
    #12 $display("%h %h", q8, q16);
    $finish;
  end
endmodule
