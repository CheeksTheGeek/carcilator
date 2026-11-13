// LRM 16.9.3, 16.14.7 (lane v9-lrm16b).
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE inferred_clock_formal
// default clocking @(negedge clk1) and default disable iff rst1; a1 uses both through $inferred_clock/$inferred_disable,
// a2 passes its own clock and a constant disable.  clk1 posedges at 5,15,..., negedges at 10,20,...  a and b are high
// from t=37 to t=47 (seen at the negedge 40 and the posedge 45); c stays low, so |=> c fails one tick later:
// a1 at the negedge 50, but rst1 is high from 45 to 55 and aborts it (no failure); a2 at the posedge 55 (its disable is 0).
module t;
  bit clk1 = 0; always #5 clk1 = ~clk1;
  bit a = 0, b = 0, c = 0, rst1 = 0;
  initial begin #37 a = 1; b = 1; #10 a = 0; b = 0; end
  initial begin #45 rst1 = 1; #10 rst1 = 0; end
  default clocking @(negedge clk1); endclocking
  default disable iff rst1;
  property p_triggers(start_event, end_event, form, clk = $inferred_clock, rst = $inferred_disable);
    @clk disable iff (rst) (start_event ##0 end_event[->1]) |=> form;
  endproperty
  int f1 = 0, f2 = 0;
  a1: assert property (p_triggers(a, b, c)) else f1++;
  a2: assert property (p_triggers(a, b, c, posedge clk1, 1'b0)) else f2++;
  initial begin #100;
    chk("16.14.7.inferred-clock-and-disable-from-defaults", f1 == 0);
    chk("16.14.7.explicit-actuals-replace-inferred-defaults", f2 == 1);
    $finish; end
endmodule
//// PROBE sampled_fn_proc_clock
// $rose in an always @(posedge clk2) block (outside any assertion) is clocked by clk2 (16.9.3): the pulse of a between
// two clk2 ticks is not seen.  clk2 posedges at 10,30,50,...; a is high 3..7 (never sampled), high 25..45, low after.
module t;
  bit clk2 = 0; initial begin #10 forever #10 clk2 = ~clk2; end   // posedges at 10, 30, 50, ...
  bit a = 0;
  initial begin #3 a = 1; #4 a = 0; #18 a = 1; #20 a = 0; end    // 3, 7, 25, 45
  int rose = 0, fell = 0;
  always @(posedge clk2) begin
    if ($rose(a)) rose++;
    if ($fell(a)) fell++;
  end
  initial begin #120;
    chk("16.9.3.rose-in-procedure-uses-procedure-clock", rose == 1);
    chk("16.9.3.fell-in-procedure-uses-procedure-clock", fell == 1);
    $finish; end
endmodule
