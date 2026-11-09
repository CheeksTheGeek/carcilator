// LRM 17: checkers.  clk posedges at 5, 15, 25, ...
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE static_basic
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 0; int f = 0;
  checker my_check1 (logic test_sig, event clock);
    default clocking @clock; endclocking
    a1: assert property (test_sig) else f++;
  endchecker
  my_check1 c(a, posedge clk);
  initial begin #12 a = 1; #5 ; #20 chk("17.3.static-checker-instance-checks", f == 1); $finish; end
endmodule
//// PROBE output_arg
module t;
  bit clk = 0; always #5 clk = ~clk;
  logic [3:0] bus = 4'b0001; bit failure;
  checker mutex (logic [3:0] sig, event clock, output bit failure);
    assert property (@clock $onehot0(sig)) failure = 1'b0; else failure = 1'b1;
  endchecker
  mutex check_bus(bus, posedge clk, failure);
  initial begin
    #7 chk("17.3.output-arg-pass-value", failure == 1'b0);
    #10 bus = 4'b0011;
    #10 chk("17.3.output-arg-fail-value", failure == 1'b1);
    $finish;
  end
endmodule
//// PROBE default_input_and_output_init
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit inp = 1; int ctr_out;
  checker my_check4 (input logic in, en = 1'b1, event clock, output int ctr = 0);
    default clocking @clock; endclocking
    always_ff @clock if (en && in) ctr <= ctr + 1;
  endchecker
  my_check4 c(inp, , posedge clk, ctr_out);
  initial begin #1 chk("17.2.output-init-value", ctr_out == 0); #45 chk("17.2.default-input-value-used", ctr_out == 5); $finish; end
endmodule
//// PROBE named_ports
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit x = 1, y = 1; int f = 0;
  checker chk2 (logic a, b, event clock);
    default clocking @clock; endclocking
    assert property (a == b) else f++;
  endchecker
  chk2 c1(.a(x), .b(y), .clock(posedge clk));
  initial begin #30 chk("17.3.named-port-connection", f == 0); $finish; end
endmodule
//// PROBE wildcard_ports
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit a = 1, b = 0; int f = 0;
  checker chk3 (logic a, b, bit clk);
    assert property (@(posedge clk) a == b) else f++;
  endchecker
  chk3 c(.*);
  initial begin #30 chk("17.3.wildcard-port-connection", f == 3); $finish; end
endmodule
//// PROBE procedural_instance
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit en = 0, a = 1; int f = 0;
  checker c1 (event clk, logic a);
    default clocking @clk; endclocking
    p2: assert property (a == 0) else f++;
  endchecker
  always @(posedge clk) begin
    if (en) c1 inside_chk(posedge clk, a);
  end
  initial begin #12 en = 1; #40 chk("17.3.procedural-checker-runs-when-reached", f == 4); $finish; end
endmodule
//// PROBE variables_always_ff
module t;
  bit clk = 0; always #5 clk = ~clk;
  bit in = 0; int f = 0;
  checker cc (logic in, event clk);
    bit d1 = 0;
    always_ff @clk d1 <= in;
    assert property (@clk d1 == $past(in)) else f++;
  endchecker
  cc c(in, posedge clk);
  initial begin #6 in = 1; #10 in = 0; #10 in = 1; #30 chk("17.5.always_ff-checker-variable", f == 0); $finish; end
endmodule
//// PROBE counter_model
module t;
  bit clk = 0; always #5 clk = ~clk;
  int f = 0; logic flag = 0;
  checker counter_model(logic flag, event clk);
    bit [2:0] counter = '0;
    always_ff @clk counter <= counter + 1'b1;
    assert property (@clk counter == 0 |-> flag) else f++;
  endchecker
  counter_model c(flag, posedge clk);
  initial begin #100 chk("17.7.checker-variable-counter", f == 2); $finish; end   // counter == 0 at ticks 0 and 8
endmodule
//// PROBE initial_assert
module t;
  bit clk = 0; always #5 clk = ~clk; int f = 0; bit a = 0;
  checker ci(event clk, logic a);
    initial begin
      a1: assert (1);
      @(clk);
      a2: assert (!a) else f++;
    end
  endchecker
  ci c(posedge clk, a);
  initial begin #20 chk("17.5.checker-initial-procedure", f == 0); $finish; end
endmodule
//// PROBE final_proc
module t;
  int n = 0;
  checker cf(logic a);
    final begin
      $display("PASS 17.5.checker-final-procedure");
    end
  endchecker
  cf c(1'b1);
  initial #10 $finish;
endmodule
//// PROBE function_in_checker
module t;
  bit clk = 0; always #5 clk = ~clk;
  int f = 0; bit [3:0] v = 4'b0110;
  checker cfn(logic [3:0] v, event clk);
    function automatic bit even_parity(logic [3:0] x); return ^x == 0; endfunction
    assert property (@clk even_parity(v)) else f++;
  endchecker
  cfn c(v, posedge clk);
  initial begin #12 v = 4'b0111; #20 chk("17.8.function-in-checker", f == 2); $finish; end
endmodule
//// PROBE context_inference
module t;
  bit clk = 0; always #5 clk = ~clk;
  int f = 0; bit a = 0;
  checker cctx (logic test_sig, event clock = $inferred_clock, logic reset = $inferred_disable);
    a1: assert property (@clock disable iff (reset) test_sig) else f++;
  endchecker
  always @(posedge clk) begin
    cctx my_check2(a);
  end
  initial begin #32 chk("17.4.inferred-clock-and-disable", f == 3); $finish; end
endmodule
//// PROBE generate_in_checker
module t;
  bit clk = 0; always #5 clk = ~clk;
  int f = 0; bit [1:0] a = 2'b01;
  checker cg(logic [1:0] a, event clk);
    for (genvar i = 0; i < 2; i++) begin : g
      assert property (@clk a[i] == (i == 0)) else f++;
    end
  endchecker
  cg c(a, posedge clk);
  initial begin #30 chk("17.2.checker-generate-for", f == 0); $finish; end
endmodule
//// PROBE nested_checker
module t;
  bit clk = 0; always #5 clk = ~clk;
  int f = 0; bit a = 0;
  checker outer(logic a, event clk);
    checker inner(logic x, event c);
      assert property (@c x) else f++;
    endchecker
    inner i1(a, clk);
  endchecker
  outer o(a, posedge clk);
  initial begin #30 chk("17.2.checker-instantiates-checker", f == 3); $finish; end
endmodule
//// PROBE rand_const
module t;
  bit clk = 0; always #5 clk = ~clk;
  int f = 0;
  checker cr(event clk);
    rand const bit [3:0] idx;
    bit [3:0] seen = 0; bit first = 1;
    always_ff @clk begin
      if (first) begin seen <= idx; first <= 0; end
      else if (seen != idx) $display("FAIL 17.7.const-free-var-keeps-value");
    end
  endchecker
  cr c(posedge clk);
  initial begin #60 $display("PASS 17.7.const-free-var-keeps-value"); $finish; end
endmodule
