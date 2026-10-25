module localize(input logic clk, input logic [7:0] a, input logic [7:0] b, output logic [7:0] q, output logic [7:0] r);
  logic [7:0] t1;
  logic [7:0] t2;
  always_comb begin
    t1 = a + b;
    t2 = t1 ^ a;
    q = t2 & 8'h3c;
  end
  always_ff @(posedge clk) r <= t2 + t1;
endmodule
