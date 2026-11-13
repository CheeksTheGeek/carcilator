`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 16.14.6 and 24: a concurrent assertion in a program's initial procedure starts one attempt at
// the next tick of its clock (clocking-event argument of the property)
module t;
  reg clk = 0;
  reg a = 0, b = 0;
  always #5 clk = ~clk;
  program p;
    int fails = 0, passes = 0;
    initial begin
      @(negedge clk);
      // starts at the next posedge (t=15): a is 1 then, b is 0 then -> fail
      assert property (@(posedge clk) a |-> b) passes++; else fails++;
    end
    initial begin
      #1 a = 1;
      #50 begin
        `CHK("24.assert-in-program-initial-fails-once", fails == 1)
        `CHK("24.assert-in-program-initial-no-pass", passes == 0)
        $finish;
      end
    end
  endprogram
  p u ();
endmodule
