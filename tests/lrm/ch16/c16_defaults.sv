// Run WITHOUT --coverage-user / --no-stop-fail: what a plain build does with LRM-mandated defaults (LRM 16.14.1, 16.14.3).
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE cover_action
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 1; int n = 0;
  cover property (@(posedge clk) a) n++;
  initial begin #72; chk("16.14.3.default-build-cover-pass-action-runs", n == 7); $finish; end
endmodule
//// PROBE immediate_cover_action
module t;
  int n = 0;
  initial begin cover (1) n++; chk("16.3.default-build-immediate-cover-pass-action-runs", n == 1); $finish; end
endmodule
//// PROBE default_error_continues
module t;
  bit clk = 0; always #5 clk = ~clk; bit a = 0; int later = 0;
  assert property (@(posedge clk) a);                               // fails at every tick; default action is $error (non-fatal)
  initial begin #32 later = 1; chk("16.14.1.default-build-error-does-not-stop", later == 1); $finish; end
endmodule
//// PROBE immediate_default_error_continues
module t;
  int later = 0;
  initial begin assert (0); later = 1; chk("16.3.default-build-immediate-error-does-not-stop", later == 1); $finish; end
endmodule
