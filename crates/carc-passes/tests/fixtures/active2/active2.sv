// V3Active: change-only sensitivity lists, unique-if latch rules, final with <=.
module top (
    input a,
    input b,
    input c,
    output reg x,
    output reg y,
    output reg z,
    output reg u,
    output reg v,
    output reg [1:0] p,
    output reg q
);
  // Only change items and only listed signals are read: becomes combinational.
  always @(a or b) x = a & b;
  // Reads c, which is not in the list: stays an event-triggered process.
  always @(a or b) y = a | c;
  // unique if without else: the missing else is unreachable, no latch.
  always @* begin
    unique if (a) z = b;
    else if (c) z = 1'b0;
  end
  // unique0 if can fall through: latch.
  always @* begin
    unique0 if (a) u = b;
  end
  // Both nested branches assign: no latch.
  always @* begin
    if (a) begin
      if (b) v = 1'b0;
      else v = 1'b1;
    end else v = c;
  end
  // Two outputs, one partially assigned.
  always @* begin
    p[0] = a;
    if (b) p[1] = c;
  end
  final begin
    q <= 1'b1;
  end
endmodule
