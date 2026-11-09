// LRM 16.3, 16.4: immediate and deferred assertions
function automatic void chk(string id, bit ok);
  $display("%s %s", ok ? "PASS" : "FAIL", id);
endfunction
//// PROBE simple
module t;
  int p = 0, f = 0, cv = 0, cv0 = 0;
  logic [3:0] v4 = 4'b0100;
  initial begin
    assert (1) p++; else f++;
    chk("16.3.pass-action", p == 1 && f == 0);
    assert (0) p++; else f++;
    chk("16.3.fail-action", p == 1 && f == 1);
    assert (1'bx) p++; else f++;
    chk("16.3.x-is-false", f == 2);
    assert (1'bz) p++; else f++;
    chk("16.3.z-is-false", f == 3);
    assert (v4) p++; else f++;
    chk("16.3.nonzero-is-true", p == 2);
    assert (0) else f++;
    chk("16.3.pass-omitted-else-only", f == 4);
    assert (1) p = 10; chk("16.3.action-runs-immediately", p == 10);
    cover (1) cv++;
    cover (0) cv0++;
    cover (1'bx) cv0++;
    chk("16.3.cover-pass", cv == 1);
    chk("16.3.cover-fail-no-action", cv0 == 0);
    assume (0) else f++;
    chk("16.3.assume-runs-fail-action", f == 5);
    assume (1) p++; else f++;
    chk("16.3.assume-pass-action", p == 11);
    $finish;
  end
endmodule
//// PROBE function_cond
module t;
  int count = 0, count1 = 0; event ev; int ge = 0;
  function bit myfunc(int a, int b); count++; return a == b; endfunction
  initial begin
    assert (myfunc(1, 1)) count1 = count1 + 1; else ->ev;
    assert (myfunc(1, 2)) count1 = count1 + 1; else ->ev;
    chk("16.3.function-in-expression", count == 2 && count1 == 1);
    #1 chk("16.3.fail-action-triggers-event", ge == 1);
    $finish;
  end
  always @(ev) ge++;
endmodule
//// PROBE fail_time
module t;
  time ft = 0; int n = 0;
  initial begin
    #10;
    assert (0) else begin ft = $time; #5; n = 1; end
    chk("16.3.fail-action-may-delay", ft == 10 && $time == 15 && n == 1);
    $finish;
  end
endmodule
//// PROBE label
module t;
  int n = 0;
  initial begin
    chk_l: assert (1) n++;
    chk("16.3.labeled-assert-runs", n == 1);
    $finish;
  end
endmodule
//// PROBE deferred_glitch
module t;
  bit x = 0; wire nx; assign nx = !x;
  int fails = 0, passes = 0;
  task automatic rf(); fails++; endtask
  always_comb begin : b1
    a2: assert #0 (nx != x) else rf();
  end
  initial begin
    #1 x = 1; #1 x = 0; #1 x = 1; #1;
    chk("16.4.2.deferred-no-glitch-report", fails == 0);
    $finish;
  end
endmodule
//// PROBE deferred_basic
module t;
  bit x = 0; int fails = 0, pass = 0, cvn = 0;
  task automatic rf(); fails++; endtask
  task automatic rp(); pass++; endtask
  task automatic rc(); cvn++; endtask
  always @(x) begin : b1
    a1: assert #0 (x == 0) rp(); else rf();
    c1: cover #0 (x == 1) rc();
  end
  initial begin
    #1 x = 1;
    #1 chk("16.4.deferred-fail-reported-once", fails == 1);
    chk("16.4.deferred-cover", cvn == 1);
    #1 x = 0;
    #1 chk("16.4.deferred-pass-reported", pass == 1);
    $finish;
  end
endmodule
//// PROBE deferred_flush
module t;
  bit x = 0; int fails = 0;
  task automatic rf(); fails++; endtask
  always @(x) begin : b1
    a1: assert #0 (x == 0) else rf();
  end
  initial begin
    #1 x = 1; #0 x = 0;               // process re-triggers in the same step: the first failure is flushed
    #1 chk("16.4.2.flush-on-resume", fails == 0);
    x = 1;
    #1 chk("16.4.2.single-failure-reported", fails == 1);
    $finish;
  end
endmodule
//// PROBE deferred_disable
module t;
  bit bad = 0, ok = 0; int fails = 0;
  task automatic rf(); fails++; endtask
  always @(bad or ok) begin : b1
    a1: assert #0 (!bad) else rf();
    if (ok) disable a1;
  end
  initial begin
    #1 bad = 1;
    #1 chk("16.4.4.fail-reported", fails == 1);
    #1 ok = 1; bad = 0; bad = 1;                 // ok settles at 1
    #1 chk("16.4.4.disable-cancels-pending", fails == 1);
    $finish;
  end
endmodule
//// PROBE deferred_args
module t;
  int vv = 3, got_v = -1, got_r = -1;
  task automatic by_val(int a); got_v = a; endtask
  task automatic by_ref(ref int a); got_r = a; endtask
  initial begin
    a1: assert #0 (0) else by_val(vv);
    a2: assert #0 (0) else by_ref(vv);
    vv = 7;
    #1;
    chk("16.4.args-by-value-evaluated-at-assert", got_v == 3);
    chk("16.4.args-by-ref-read-in-reactive", got_r == 7);
    $finish;
  end
endmodule
//// PROBE deferred_final
module t;
  int vv = 3, got_r = -1, n = 0;
  task automatic by_ref(ref int a); got_r = a; n++; endtask
  initial begin
    a1: assert final (0) else by_ref(vv);
    vv <= 9;
    #1;
    chk("16.4.final-ref-postponed-value", got_r == 9 && n == 1);
    $finish;
  end
endmodule
//// PROBE static_deferred
module t;
  bit a = 0, b = 0; int fails = 0;
  task automatic rf(); fails++; endtask
  a1: assert #0 (a == b) else rf();
  initial begin
    #1 a = 1;
    #1 chk("16.4.3.static-deferred-fails", fails == 1);
    b = 1;
    #1 chk("16.4.3.static-deferred-passes", fails == 1);
    $finish;
  end
endmodule
//// PROBE two_processes
module t;
  bit x = 0, y = 0; int fails = 0;
  function automatic void rf(); fails++; endfunction
  function automatic bit f(int a, int b);
    a1: assert #0 (a == b) else rf();
    return 1;
  endfunction
  bit s1, s2;
  always @(x) begin : b1 s1 = f(x, 0); end
  always @(y) begin : b2 s2 = f(y, 0); end
  initial begin
    #1 x = 1; y = 1;
    #1 chk("16.4.5.independent-per-process-queues", fails == 2);
    $finish;
  end
endmodule
