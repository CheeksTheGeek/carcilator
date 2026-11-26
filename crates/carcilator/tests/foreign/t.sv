// Foreign modules (docs/design/foreign.md): two instances of a clocked Rust counter and a combinational Rust adder.
(* carc_foreign = "toy::Ctr", carc_clock = "clk" *)
module Ctr #(parameter int Step = 1, parameter string Tag = "c") (input clk, input en, output [7:0] q);
endmodule
(* carc_foreign = "toy::Add" *)
module Add (input [7:0] a, input [7:0] b, output [7:0] s);
endmodule
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg en;
  wire [7:0] q1, q2, s;
  Ctr #(.Step(1), .Tag("one")) c1 (.clk(clk), .en(en), .q(q1));
  Ctr #(.Step(3), .Tag("three")) c2 (.clk(clk), .en(en), .q(q2));
  Add a (.a(q1), .b(q2), .s(s));
  initial begin #12 en = 0; #10 en = 1; end
  always @(negedge clk) $display("%0t q1=%0d q2=%0d s=%0d", $time, q1, q2, s);
  initial #400 $finish;
endmodule
