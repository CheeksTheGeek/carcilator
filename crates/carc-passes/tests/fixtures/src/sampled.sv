module sampled(input logic clk, input logic [3:0] d, output logic [3:0] q, output logic ok);
  logic [3:0] r;
  always_ff @(posedge clk) begin
    r <= d;
    q <= $sampled(r);
  end
  always @(posedge clk) ok <= ($sampled(d) == r);
endmodule
