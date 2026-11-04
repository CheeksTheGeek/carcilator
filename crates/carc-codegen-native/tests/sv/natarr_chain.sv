// A chain of whole-array copies: a timed initial takes a1 out of the native fields, each
// round of the replan then forces the next always_comb of the chain onto the event kernel
// (more rounds than the replan loop used to allow). The counter stays static.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] cnt = 0;
  always @(posedge clk) cnt <= cnt + 8'd3;
  logic [7:0] a0 [0:3];
  logic [7:0] a1 [0:3];
  logic [7:0] a2 [0:3];
  logic [7:0] a3 [0:3];
  logic [7:0] a4 [0:3];
  logic [7:0] a5 [0:3];
  logic [7:0] a6 [0:3];
  logic [7:0] a7 [0:3];
  logic [7:0] a8 [0:3];
  logic [7:0] a9 [0:3];
  logic [7:0] a10 [0:3];
  logic [7:0] a11 [0:3];
  logic [7:0] a12 [0:3];
  logic [7:0] a13 [0:3];
  logic [7:0] a14 [0:3];
  initial begin
    for (int j=0;j<4;j++) a0[j] = 8'(j+1);
    #1; a1 = a0;
  end
  always_comb a2 = a1;
  always_comb a3 = a2;
  always_comb a4 = a3;
  always_comb a5 = a4;
  always_comb a6 = a5;
  always_comb a7 = a6;
  always_comb a8 = a7;
  always_comb a9 = a8;
  always_comb a10 = a9;
  always_comb a11 = a10;
  always_comb a12 = a11;
  always_comb a13 = a12;
  always_comb a14 = a13;
  initial begin #44; $display("%0d %0d %0d", a14[0], a14[3], cnt); $finish; end
endmodule
