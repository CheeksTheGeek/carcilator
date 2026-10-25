module delayed_whole(input logic clk, input logic [7:0] d, input logic [1:0] k, output logic [7:0] o, output logic [7:0] p);
  typedef struct { logic [3:0] a; logic [3:0] b; } s_t;
  s_t sa [0:1];
  logic [7:0] w [0:1];
  logic [7:0] w2 [0:1];
  logic [7:0] u [0:1];
  always_ff @(posedge clk) begin
    w <= w2;
    w2[0] <= d;
    w2[1] <= d;
    u[0] <= d;
    u[1] <= d + 8'd1;
    sa[k[0]].a <= d[3:0];
  end
  assign o = w[k[0]] ^ u[k[0]];
  assign p = {sa[0].a, sa[1].a};
endmodule
