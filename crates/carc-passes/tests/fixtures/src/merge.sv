module merge(input clk, input s, input t, input [7:0] a, b, c,
             output reg [7:0] x, y, z, w, output reg p, q, r,
             output reg [7:0] u, v, k, l);
  reg [7:0] m [0:3];
  always @(posedge clk) begin
    x <= s ? a : b;
    y <= s ? b : c;
    p <= s & a[0];
    z <= s ? c : a;
    q <= s;
    m[0] <= s ? a : c;
    m[1] <= s ? b : a;
    w <= t ? a : c;
    r <= t & b[1];
    if (s) u <= a;
    if (s) v <= b;
    else v <= c;
    if (t) begin
      u <= u + 8'd1;
      $display("t %d", u);
    end
    if (t) y <= y ^ b;
  end
  always_comb begin
    if (s) begin
      k = a;
      l = b;
    end else begin
      k = c;
      l = a;
    end
  end
endmodule
