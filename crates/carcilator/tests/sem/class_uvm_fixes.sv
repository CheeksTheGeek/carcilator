// The class constructs UVM needs (found running uvm_pkg): a default argument is evaluated with the
// callee's `this`, a static method called through a handle, a null arm of ?: in a class-typed
// expression, equality of queues, push_back on an associative array's missing queue entry, and
// wait on a static class property in a static task.
class A;
  int v = 7;
  function int get_default(); return v; endfunction
  function int f(int a = get_default()); return a; endfunction
  static function int sf(int x); return x + 1; endfunction
  static int sq[$];
  static int woke;
  static task waiter();
    wait (sq.size() != 0);
    woke = sq.size();
  endtask
endclass

class B;
  A m_a;
  int v = 99;
  function int get_default(); return v; endfunction   // the caller's, not the callee's
  function int run(); return m_a.f(); endfunction
  function A pick(bit c); return c ? m_a : null; endfunction
endclass

module t;
  int bad;
  B b;
  A a;
  string s1[$], s2[$];
  int q1[$], q2[$];
  int aq[int][$];
  initial begin
    a = new; b = new; b.m_a = a;
    if (b.run() != 7) begin bad++; $display("default argument used the caller's this: %0d", b.run()); end
    if (a.sf(4) != 5) begin bad++; $display("static through handle"); end
    if (b.pick(1) != a || b.pick(0) != null) begin bad++; $display("null arm"); end
    s1 = '{"a", "b"}; s2 = '{"a", "b"};
    q1 = '{1, 2, 3}; q2 = '{1, 2, 3};
    if (!(s1 == s2) || (s1 != s2) || !(q1 === q2)) begin bad++; $display("queue equality"); end
    q2[2] = 4;
    if (q1 == q2 || !(q1 !== q2)) begin bad++; $display("queue inequality"); end
    s2.push_back("c");
    if (s1 == s2) begin bad++; $display("queue size differs"); end
    aq[3].push_back(5); aq[3].push_back(6);
    if (aq[3].size() != 2 || aq[3][1] != 6) begin bad++; $display("assoc queue push %0d", aq[3].size()); end
    fork A::waiter(); join_none
    #5 A::sq.push_back(1);
    #5 if (A::woke != 1) begin bad++; $display("static wait did not wake"); end
    if (bad == 0) $display("PASS"); else $display("FAIL %0d", bad);
    $finish;
  end
endmodule
