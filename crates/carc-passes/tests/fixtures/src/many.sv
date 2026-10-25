module many(input logic clk, input logic [7:0] a, input logic [7:0] b, output logic [7:0] x, output logic [7:0] y,
            output logic [7:0] z);
  always_ff @(posedge clk) x <= a + b;
  always_ff @(posedge clk) y <= a + b;
  always_ff @(posedge clk) z <= a + b;
  logic [7:0] u, v;
  always_comb u = a ^ b;
  always_comb v = a ^ b;
  function automatic [7:0] f(input [7:0] p); return p + 8'd1; endfunction
  logic [7:0] fa, fb;
  always_comb fa = f(a);
  always_comb fb = f(b);
endmodule
