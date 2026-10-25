module funcopt(input logic [39:0] a, input logic [39:0] b, input logic [17:0] c, input logic [8:0] d, input logic [4:0] e, input logic [1:0] s, output logic [199:0] o, output logic [111:0] p, output logic [95:0] q, output logic [199:0] r);
  logic [199:0] t;
  always_comb begin
    o = {a, b, c, d, e, s, 1'b1, a[3:0], b[7:0], c[2:0]};
    p = {a[19:0], b, c, d[3:0], e};
    q = {a[9:0], 12'h5a5, b[20:0], c, d, e, s, e};
    t = {s, e, d, c, b, a, s, e[1:0], 3'b101, d, c[5:0], 11'h7ff};
    r = t + {a, a, a, a, a};
  end
endmodule
