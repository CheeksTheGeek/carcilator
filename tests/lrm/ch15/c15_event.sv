// LRM 15.5: named events
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE trigger
module t;
  event a; int n;
  initial begin
    n = 0;
    fork begin @a; n++; end begin #1 -> a; end join
    chk("15.5.1.trigger-unblocks", n == 1);
    $finish;
  end
endmodule
//// PROBE trigger_before_wait
module t;
  event a; int n = 0;
  initial begin
    fork
      begin -> a; end
      begin @a; n++; end
    join_none
    #3 chk("15.5.2.late-waiter-blocked", n == 0);
    $finish;
  end
endmodule
//// PROBE alias_arg
module t;
  event done, done_too = done; int n = 0;
  task automatic trigger(event ev); -> ev; endtask
  initial begin
    fork
      begin @done_too; n++; end
      #1 trigger(done);
    join
    chk("15.5.3.alias-and-event-arg", n == 1);
    $finish;
  end
endmodule
//// PROBE triggered
module t;
  event blast; int n = 0;
  initial begin
    fork
      -> blast;
      begin wait (blast.triggered); n = 1; end
    join
    chk("15.5.3.triggered-wait", n == 1);
    chk("15.5.3.triggered-true-same-step", blast.triggered === 1'b1);
    #1;
    chk("15.5.3.triggered-false-next-step", blast.triggered === 1'b0);
    $finish;
  end
endmodule
//// PROBE triggered_null
module t;
  event nn = null;
  initial begin chk("15.5.3.triggered-null-false", nn.triggered === 1'b0); $finish; end
endmodule
//// PROBE nb_trigger
module t;
  event en; int n = 0;
  initial begin
    fork
      begin @en; n = 1; end
      begin ->> en; chk("15.5.1.nb-trigger-not-immediate", n == 0); end
    join
    chk("15.5.1.nb-trigger-effect", n == 1);
    $finish;
  end
endmodule
//// PROBE nb_trigger_delay
module t;
  event en; int n = 0; realtime t0;
  initial begin
    t0 = $realtime;
    fork
      begin @en; n = 1; end
      begin ->> #5 en; end
    join
    chk("15.5.1.nb-trigger-delay", n == 1 && $realtime - t0 == 5);
    $finish;
  end
endmodule
//// PROBE event_array
module t;
  event arr[3]; int n = 0; int idx = 1;
  initial begin
    fork
      begin @arr[idx]; n = 1; end
      begin #1 idx = 2; #1 -> arr[1]; end
    join
    chk("15.5.1.event-array-index-sampled", n == 1);
    $finish;
  end
endmodule
//// PROBE merge
module t;
  event e1, e2, e3; int h1 = 0, h2 = 0, h3 = 0;
  initial begin
    e1 = e2;
    fork
      begin forever @e1 h1++; end
      begin forever @e2 h2++; end
      begin forever @e3 h3++; end
    join_none
    #1 -> e1; #1 -> e2; #1 -> e3;
    #1;
    chk("15.5.5.1.merge-trigger-either", h1 == 2 && h2 == 2 && h3 == 1);
    e3 = e1; e2 = e3;
    fork begin forever @e3 h3 += 100; end join_none
    #1 -> e3; #1;
    chk("15.5.5.1.merge-chain", h3 == 101 && h1 == 3 && h2 == 3);
    $finish;
  end
endmodule
//// PROBE reassign
module t;
  event E1, E2; int t1 = 0, t2 = 0;
  initial begin
    fork
      begin forever @E2 t1++; end
      begin forever @E1 t2++; end
      begin E2 = E1; #1 -> E2; #1 -> E2; end
    join_none
    #5;
    chk("15.5.5.1.reassign-old-waiter-stays", t1 == 0 && t2 == 2);
    $finish;
  end
endmodule
//// PROBE null_event
module t;
  event nn = null, e1;
  initial begin
    -> nn;
    chk("15.5.5.2.trigger-null-noop", 1);
    chk("15.5.5.3.eq-null", nn == null && !(nn != null));
    chk("15.5.5.3.neq-null", e1 != null);
    chk("15.5.5.3.case-eq-null", nn === null && e1 !== null);
    $finish;
  end
endmodule
//// PROBE event_bool
module t;
  event nn = null, e1; bit a, b;
  initial begin
    if (nn) a = 1; else a = 0;
    if (e1) b = 1; else b = 0;
    chk("15.5.5.3.bool-null-false", a == 0);
    chk("15.5.5.3.bool-nonnull-true", b == 1);
    $finish;
  end
endmodule
//// PROBE event_eq
module t;
  event e1, e3; event e2 = e1;
  initial begin
    chk("15.5.5.3.eq-event", e1 == e2 && e1 === e2 && !(e1 != e2));
    chk("15.5.5.3.neq-event", e1 != e3 && e1 !== e3);
    $finish;
  end
endmodule
//// PROBE wait_order_ok
module t;
  event x, y, z; bit success = 0;
  initial begin
    fork
      begin wait_order(x, y, z) success = 1; else success = 0; end
      begin #1 -> x; #1 -> y; #1 -> z; end
    join
    chk("15.5.4.wait_order-success", success == 1);
    $finish;
  end
endmodule
//// PROBE wait_order_fail
module t;
  event x, y, z; bit success = 1;
  initial begin
    fork
      begin wait_order(x, y, z) success = 1; else success = 0; end
      begin #1 -> y; #1 -> x; #1 -> z; end
    join
    chk("15.5.4.wait_order-fail-else", success == 0);
    $finish;
  end
endmodule
//// PROBE wait_order_repeat
module t;
  event x, y; bit success = 0;
  initial begin
    fork
      begin wait_order(x, y) success = 1; else success = 0; end
      begin #1 -> x; #1 -> x; #1 -> y; end
    join
    chk("15.5.4.wait_order-repeat-preceding", success == 1);
    $finish;
  end
endmodule
//// PROBE null_waiters
module t;
  event e; int n = 0;
  initial begin
    fork begin @e; n++; end join_none
    #1 e = null;
    #1 -> e;
    #1 chk("15.5.5.2.null-waiters-never-wake", n == 0);
    $finish;
  end
endmodule
//// PROBE decl_alias_reassign
module t;
  event e1, e3; event e2 = e1; int n2 = 0, n3 = 0;
  initial begin
    fork begin forever @e2 n2++; end begin forever @e3 n3++; end join_none
    #1 e1 = e3; -> e1;
    #1 chk("15.5.5.1.decl-alias-keeps-old-object", n2 == 0 && n3 == 1);
    -> e2;
    #1 chk("15.5.5.1.decl-alias-old-object-triggers", n2 == 1 && n3 == 1);
    $finish;
  end
endmodule
//// PROBE array_elem
module t;
  event ea [2]; event p; int n = 0, m = 0;
  initial begin
    p = ea[1];
    fork begin @(ea[1]); n++; end begin @(ea[0]); m++; end join_none
    #1 -> p;
    #1 chk("15.5.5.1.array-element-merge", n == 1 && m == 0);
    #1 -> ea[0];
    #1 chk("15.5.5.1.array-element-own-object", m == 1);
    $finish;
  end
endmodule
//// PROBE event_arg
module t;
  event e1, e2; int n = 0;
  task automatic trig(event x); -> x; endtask
  initial begin
    e1 = e2;
    fork begin @e2; n++; end join_none
    #1 trig(e1);
    #1 chk("15.5.5.1.event-argument-of-merged", n == 1);
    $finish;
  end
endmodule
//// PROBE cond_arm
module t;
  event a, b, c; bit s = 1; int na = 0, nb = 0;
  initial begin
    c = s ? a : b;
    fork begin forever @a na++; end begin forever @b nb++; end join_none
    #1 -> c;
    #1 chk("15.5.5.1.conditional-source", na == 1 && nb == 0);
    $finish;
  end
endmodule
//// PROBE two_instances
module sub(input int k);
  event e, f; int n = 0;
  initial begin
    if (k == 1) e = f;
    fork begin @e; n++; end join_none
    #1 -> f;
    #1 begin if (k == 0) chk("15.5.5.1.instance-0-own-object", n == 0); else chk("15.5.5.1.instance-1-merged", n == 1); end
  end
endmodule
module t;
  sub s0(0); sub s1(1);
  initial #5 $finish;
endmodule
//// PROBE trigger_through_assign_chain
module t;
  event a, b, c; int n = 0;
  initial begin
    b = a; c = b;
    fork begin @a; n++; end join_none
    #1 -> c;
    #1 chk("15.5.5.1.chain-trigger-via-last", n == 1);
    $finish;
  end
endmodule
//// PROBE wait_order_default_error
module t;
  event x, y;
  initial begin
    fork
      wait_order(x, y);
      begin #1 -> y; #1 -> x; end
    join
    $finish;
  end
endmodule
// LOG 15.5.4.wait_order-default-error (Error|ERROR|error)
//// PROBE wait_order_first_persistent
module t;
  event x, y; bit s1 = 0, s2 = 0;
  initial begin
    -> x;                                                        // x stays triggered for this time step
    wait_order(x, y) s1 = 1; else s1 = 0;                        // only the first event may use the persistent state
    chk("15.5.4.wait_order-first-persistent", s1 == 1);
    $finish;
  end
  initial begin #1 -> y; end
endmodule
//// PROBE wait_order_second_not_persistent
module t;
  event x, y; bit s = 0;
  initial begin
    -> y;                                                        // y triggered earlier in this time step
    wait_order(x, y) s = 1; else s = 0;                          // does not count: only the first event can be persistent
    chk("15.5.4.wait_order-second-not-persistent", s == 1);
    $finish;
  end
  initial begin #1 -> x; #1 -> y; end
endmodule
//// PROBE triggered_class_event
class Cls;
  event e;
  task trig_b(); -> e; endtask
  task trig_nb(); ->> e; endtask
endclass
module t;
  Cls c;
  int w1 = 0, w2 = 0, w3 = 0;
  initial begin
    c = new;
    fork
      begin wait (c.e.triggered); w1 = 1; end                    // woken by a blocking trigger
      begin #5 c.trig_b(); end
    join
    #1;
    fork
      begin wait (c.e.triggered); w2 = 1; end                    // woken by a nonblocking trigger (NBA region)
      begin #5 c.trig_nb(); end
    join
    chk("15.5.3.wait-triggered-class-event-blocking", w1 == 1);
    chk("15.5.3.wait-triggered-class-event-nonblocking", w2 == 1);
    $finish;
  end
endmodule
//// PROBE triggered_local_handle
class Cls;
  event e;
  task trig_nb(); ->> e; endtask
endclass
module t;
  initial begin
    Cls c;
    c = new;
    c.trig_nb();
    wait (c.e.triggered);                                        // the nonblocking trigger happens in this time step
    chk("15.5.3.wait-triggered-local-handle", $time == 0);
    $finish;
  end
endmodule
