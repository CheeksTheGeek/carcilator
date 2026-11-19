// LRM 16.9.3, 16.14 (lane v10-sva).
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE action_clock
// 16.9.3: a sampled value function in the action block of an assertion takes the assertion's clock. b rises at 12:
// $rose(b) is 1 at the clk tick 15 only; clk2 (posedge at 3, 23, ...) would see the rise at 23.
// LOG 16.9.3.action-block-sampled-uses-assertion-clock ACT 1 15
// LOG 16.9.3.action-block-sampled-quiet-elsewhere ACT 0 5
module t;
  bit clk = 0, clk2 = 0, a = 0, b = 0; always #5 clk = ~clk;
  initial begin #3 clk2 = 1; forever begin #10 clk2 = 0; #10 clk2 = 1; end end
  initial #12 b = 1;
  assert property (@(posedge clk) a) else $display("ACT %0d %0t", $rose(b), $time);
  initial #30 $finish;
endmodule
//// PROBE places
// 16.14: concurrent assertions in an interface, a program and a generate block.
// LOG 16.14.assertion-in-interface IFC_FAIL
// LOG 16.14.assertion-in-program PRG_FAIL
// LOG 16.14.assertion-in-generate GEN_FAIL
interface ifc(input bit clk);
  bit a = 0;
  assert property (@(posedge clk) a) else $display("IFC_FAIL");
endinterface
program prg(input bit clk, input bit a);
  assert property (@(posedge clk) a) else $display("PRG_FAIL");
  initial #30;
endprogram
module t;
  bit clk = 0, a = 0; always #5 clk = ~clk;
  ifc i(clk);
  prg p(clk, a);
  if (1) begin : g
    assert property (@(posedge clk) a) else $display("GEN_FAIL");
  end
  initial #12 $finish;
endmodule
