// V3Active: clocked, combinational, latch, initial/final and shared sensitivity lists.
module top (
    input clk,
    input a,
    input b,
    input [3:0] sel,
    output reg q1,
    output reg c1,
    output reg l1,
    output reg l2,
    output reg d1,
    output reg [1:0] e1,
    output reg [1:0] f1,
    output wire w
);
  // clocked
  always @(posedge clk) q1 <= a;
  // same sensitivity list as above: shares the active
  always @(posedge clk) f1[0] <= b;
  // different sensitivity list
  always @(negedge clk or posedge a) e1 <= {a, b};
  // combinational, latch inferred (LATCH)
  always @* begin
    if (a) c1 = b;
  end
  // intentional latch
  always_latch if (a) l1 = b;
  // always_latch that is not a latch (NOLATCH)
  always_latch l2 = b;
  // non-blocking assignment in combinational process (COMBDLY)
  always @* begin
    d1 <= a & b;
  end
  assign w = a & b;
  initial f1[1] = 1'b0;
  final $display("done");
endmodule
