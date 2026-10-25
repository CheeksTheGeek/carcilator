module top(input clk, input [7:0] a, output reg [7:0] b, output reg [7:0] c,
           output reg [7:0] d, output reg [7:0] e, output reg [7:0] f,
           output reg [7:0] g);
  reg [7:0] u;
  always @(posedge clk) begin
    u = a;
    if (u[0]) begin
      // already in the good order: left alone
      c <= b;
      b <= a;
    end else begin
      // impure statements stay in order with each other; the shadow-needing pair around
      // them still swaps
      d <= a;
      $display("d %d", d);
      e <= d;
      $display("e %d", e);
      f <= e;
      g <= f;
    end
  end
endmodule
