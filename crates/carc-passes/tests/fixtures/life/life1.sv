module top(input logic clk, input logic c, input logic [7:0] a, b, output logic [7:0] o1, o2, o3, o4);
  logic [7:0] t, u, v, w, x, y, z;
  always_comb begin
    t = a;
    t = b;            // first assign is dead
    u = 8'd5;
    v = u + 8'd1;     // u is constant here
    w = 8'd9;         // set on both branches below, so dead
    if (c) begin w = a; z = a + b; end else begin w = b; z = a - b; end
    x = w ^ t;
    y = 8'd3;
    if (c) y = 8'd4;  // y not set on all paths: no deletion
    o1 = x + y + z;
    o2 = v;
  end
  always_ff @(posedge clk) begin
    o3 <= o1;
    o4 <= o2 + t;
  end
endmodule
