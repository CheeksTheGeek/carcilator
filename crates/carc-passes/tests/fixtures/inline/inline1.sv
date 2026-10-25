module leaf(input logic clk, input logic [7:0] d, output logic [7:0] q);
  logic [7:0] r;
  always_ff @(posedge clk) r <= d + 8'd1;
  assign q = r;
  function automatic [7:0] twice(input [7:0] v);
    return v << 1;
  endfunction
  wire [7:0] w = twice(r);
endmodule

module mid(input logic clk, input logic [7:0] d, output logic [7:0] q);
  logic [7:0] a, b;
  leaf u0(.clk(clk), .d(d), .q(a));
  leaf u1(.clk(clk), .d(a), .q(b));
  assign q = a ^ b;
endmodule

module keep(input logic clk, input logic [7:0] d, output logic [7:0] q);
  /*verilator no_inline_module*/
  logic [7:0] k;
  always_ff @(posedge clk) k <= d;
  assign q = k;
endmodule

module top(input logic clk, input logic [7:0] d, output logic [7:0] q, output logic [7:0] q2);
  mid m(.clk(clk), .d(d), .q(q));
  keep kk(.clk(clk), .d(d), .q(q2));
endmodule
