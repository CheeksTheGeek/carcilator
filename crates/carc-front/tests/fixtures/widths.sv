module widths(input logic [3:0] a, input logic [7:0] b, input logic signed [3:0] sa,
              output logic [8:0] o1, output logic [7:0] o2, output logic [7:0] o3,
              output logic [7:0] o4, output logic [3:0] o5, output logic o6,
              output logic signed [7:0] o7, output logic [7:0] o8);
  logic [7:0] mem [0:3];
  logic [1:0] idx;
  assign idx = a[1:0];
  assign o1 = a + b;
  assign o2 = {a, a};
  assign o3 = {2{a}};
  assign o4 = sa;
  assign o5 = b[7:4] & a;
  assign o6 = |b;
  assign o7 = sa + 4'sd1;
  assign o8 = mem[idx] + (a[0] ? b : 8'd3);
  always_ff @(negedge a[0]) mem[idx] <= b;
endmodule
