module top(input clk, input [7:0] a, output reg [7:0] b, output reg [7:0] c,
           output reg [7:0] d, output reg [7:0] e, output reg [7:0] f);
  reg [7:0] u;
  // The condition reads a variable written in the block, so V3Split keeps the 'if' whole.
  // Inside it 'b <= a; c <= b' needs a shadow for b unless the statements are swapped.
  always @(posedge clk) begin
    u = a;
    if (u[0]) begin
      b <= a;
      c <= b;
    end else begin
      d <= a ^ 8'h11;
      e <= d;
      f <= e;
    end
  end
endmodule
