module top(input clk, input reset, input [7:0] a_in, input [7:0] b_in,
           output reg [7:0] a, output reg [7:0] b,
           output reg [7:0] c, output reg [7:0] d,
           output reg [7:0] e, output reg [7:0] f);
  // reset tree: splits into a and b blocks, each with a copy of the condition
  always @(posedge clk) begin
    if (reset) begin
      a <= 8'd0;
      b <= 8'd0;
    end else begin
      a <= a_in;
      b <= b_in;
    end
  end
  // independent top-level statements
  always @(posedge clk) begin
    c <= a_in + 8'd1;
    d <= b_in ^ 8'h5a;
  end
  // impure statements stay together with the $display
  always @(posedge clk) begin
    if (reset) $display("reset %d", a_in);
    e <= a_in & b_in;
    f <= b_in | a_in;
  end
endmodule
