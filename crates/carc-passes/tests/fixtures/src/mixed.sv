module mixed(input logic clk, input logic [7:0] d, output logic [7:0] q, output logic [7:0] r);
  logic [7:0] x;
  logic [7:0] y;
  always_ff @(posedge clk) x <= d;
  always @(negedge clk) x = d ^ 8'h5a;
  always_ff @(posedge clk) begin
    y <= x + 8'd1;
    if (d[0]) y <= d;
  end
  assign q = x;
  assign r = y;
endmodule
