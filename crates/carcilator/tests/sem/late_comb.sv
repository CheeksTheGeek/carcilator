// An always_comb with a side effect is event driven; it must run after every continuous
// assignment that feeds it, not between two of them (t_math_eq).
module t;
  reg [31:0] in = 0;
  wire [3:0] out;
  int bad;  // driven by the output port; no declaration initializer (LRM 6.5, 10.5)
  Test test (.in(in), .out(out), .bad(bad));
  initial begin
    #1 in = 9;
    #1 in = 12;
    #1 in = 9;
    #1 if (bad == 0) $write("PASS\n"); else $write("FAIL bad=%0d\n", bad);
    $finish;
  end
endmodule
module Test (input [31:0] in, output [3:0] out, output int bad);
  assign out[0] = in[3:0] ==? 4'b1001;
  assign out[1] = in[3:0] !=? 4'b1001;
  assign out[2] = in[3:0] ==? 4'bx01x;
  assign out[3] = in[3:0] !=? 4'bx01x;
  wire signed [3:0] ins = in[3:0];
  wire signed [3:0] outs;
  assign outs[0] = ins ==? 4'sb1001;
  assign outs[1] = ins !=? 4'sb1001;
  assign outs[2] = ins ==? 4'sbx01x;
  assign outs[3] = ins !=? 4'sbx01x;
  initial bad = 0;
  always_comb if (out != outs) bad = bad + 1;
endmodule
