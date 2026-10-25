module top(input clk, input [7:0] a_in, input [7:0] b_in, input sel,
           output reg [7:0] x, output reg [7:0] y, output reg [7:0] z,
           output reg [7:0] w, output reg [7:0] v,
           output reg [7:0] p, output reg [7:0] q, output reg [7:0] r);
  reg [7:0] t;
  reg [7:0] u;
  // blocking write read later in the block holds x and y together, z splits off
  always @(posedge clk) begin
    t = a_in + b_in;
    x <= t;
    y <= t ^ 8'h0f;
    z <= b_in;
  end
  // condition on a block input only: the if is duplicated for w and v
  always @(posedge clk) begin
    if (sel) begin
      w <= a_in;
      v <= b_in;
    end
  end
  // condition reads a variable written in the block: the if holds p and q together
  always @(posedge clk) begin
    u = a_in;
    if (u[0]) begin
      p <= a_in;
      q <= b_in;
    end
    r <= b_in;
  end
endmodule
