// XiangShan LoadQueueReplay (RTLMeter mini-chisel6 SimTop.v 337305-337317, 341164, 341188): the
// pipeline valid bits carry no reset and no initial value (Chisel's `RegNext`/`Reg` with an enable;
// the design's own initial block seeds them only under RANDOMIZE_REG_INIT). The enable of each stage
// is computed from the next stage's valid, so with every valid X the enables are X, and
// IEEE 1800-2023 12.4 does not run an `if` whose condition is X: no stage ever loads, the three
// registers keep X for good although the inputs are all defined. `a` is that loop (initial X);
// `b` is the same logic with the two stage valids written 0 at time 0, which drains it.
module pipe(input logic clk, input logic in_valid, output logic s2v);
  logic s1v, s2v_r;
  logic ready = 1;
  wire s1_can_go = (~s2v_r | (ready & s2v_r));
  wire s0_can_go = s1_can_go;
  always @(posedge clk) begin
    if (s0_can_go) s1v <= in_valid;
    if (s1_can_go | (ready & s2v_r)) s2v_r <= s1_can_go & s1v;
  end
  assign s2v = s2v_r;
endmodule

module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic va, vb;
  logic in_valid = 1;
  pipe a(.clk(clk), .in_valid(in_valid), .s2v(va));
  pipe b(.clk(clk), .in_valid(in_valid), .s2v(vb));
  initial begin
    b.s1v = 0;
    b.s2v_r = 0;
    repeat (6) begin
      #10 $display("t=%0t a=%b b=%b a.s1v=%b", $time, va, vb, a.s1v);
    end
    $finish;
  end
endmodule
