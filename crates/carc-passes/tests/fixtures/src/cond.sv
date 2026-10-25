module cond(input logic clk, input logic c, input logic d, input logic [31:0] a, input logic [31:0] b,
            output logic [31:0] x, output logic [31:0] y, output logic [31:0] w, output logic [31:0] v, output logic [31:0] u);
  always_ff @(posedge clk) begin
    if (c) x <= a;
    if (c) y <= b;
    if (c) u <= a ^ b;
    if (d) v <= a;
    if (c) v <= b;
  end
  logic [31:0] t1, t2, t3;
  always_comb begin
    t1 = c ? a : b;
    t2 = c ? b : a;
    t3 = c ? (a + b) : (a - b);
  end
  assign w = t1 ^ t2 ^ t3;
endmodule
