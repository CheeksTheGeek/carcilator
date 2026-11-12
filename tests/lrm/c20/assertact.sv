`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 20.11: $assertcontrol (general form) and the pass/fail/vacuity action controls (Table 20-5).
module t;
  logic clk = 0; always #5 clk = ~clk;
  int pass_n = 0, fail_n = 0, vac_n = 0, nonvac_n = 0;
  logic v = 1, a = 0; int vbase;
  assert property (@(posedge clk) v) pass_n++; else fail_n++;
  assert property (@(posedge clk) !v) pass_n += 100; else fail_n += 100;
  assert property (@(posedge clk) a |-> v) begin if (a) nonvac_n++; else vac_n++; end
  initial begin
    #12;   // edge at 5 done
    `CHK("20.11.actions-default", pass_n == 1 && fail_n == 100)
    $assertpassoff;
    #10;   // edge at 15
    `CHK("20.11.assertpassoff", pass_n == 1 && fail_n == 200)
    $assertpasson;
    $assertfailoff;
    #10;   // edge at 25
    `CHK("20.11.assertfailoff", pass_n == 2 && fail_n == 200)
    $assertfailon;
    $assertcontrol(7);  // PassOff by the general form
    #10;   // edge at 35
    `CHK("20.11.assertcontrol-passoff", pass_n == 2 && fail_n == 300)
    $assertcontrol(6);  // PassOn
    $assertcontrol(4);  // Off
    #10;   // edge at 45: nothing is checked
    `CHK("20.11.assertcontrol-off", pass_n == 2 && fail_n == 300)
    $assertcontrol(3);  // On
    #10;   // edge at 55
    `CHK("20.11.assertcontrol-on", pass_n == 3 && fail_n == 400)
    begin
      vbase = vac_n;
      $assertvacuousoff;   // pass action of vacuous successes stops
      #10;                 // edge at 65
      `CHK("20.11.assertvacuousoff", vac_n == vbase)
      $assertnonvacuouson; // pass action of nonvacuous successes only: a is 0, still no vacuous pass
      #10;                 // edge at 75
      `CHK("20.11.assertnonvacuouson", vac_n == vbase)
      $assertpasson;       // both again
      #10;                 // edge at 85
      `CHK("20.11.assertpasson-restores-vacuous", vac_n == vbase + 1)
    end
    $finish;
  end
endmodule
