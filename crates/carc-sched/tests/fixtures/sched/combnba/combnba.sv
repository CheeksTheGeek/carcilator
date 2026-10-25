module combnba(input clk, input [7:0] d, output [7:0] o, output reg [7:0] q1, output reg [7:0] q2);
  wire [7:0] c = q1 + 8'd3;
  assign o = c ^ q2;
  always_ff @(posedge clk) begin
    q1 <= d;
    q2 <= c;
  end
endmodule
