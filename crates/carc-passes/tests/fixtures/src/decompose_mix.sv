module decompose_mix(input logic clk, input logic [1:0] i, input logic [7:0] d,
                     output logic [7:0] o0, output logic [7:0] o1, output logic [7:0] ov);
  logic [1:0][7:0] p;   // packed 2D, whole and part accessed
  logic [7:0] a [2];
  logic [7:0] b [2];
  logic [7:0] c [2];
  always_comb begin
    p = {d + 8'd1, d};
    a[0] = p[0];
    a[1] = p[1];
  end
  assign b = a;
  always_ff @(posedge clk) begin
    c[0] <= b[0];
    c[1] <= b[1] ^ d;
  end
  assign o0 = c[0];
  assign o1 = c[1];
  assign ov = c[i[0]];   // variable index: c must stay whole
endmodule
