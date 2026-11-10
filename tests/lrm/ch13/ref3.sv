`include "chk.svh"
// ref arguments whose actual is not a plain variable of the module (13.5.2)
//@rule 13.5.2-ref-local-visible-during-call
module r_13_5_2_ref_local_visible_during_call;
  task automatic t(ref int r); r = 1; #2 r = 2; endtask
  task automatic caller;
    int loc = 0; int mid = -1;
    fork t(loc); begin #1 mid = loc; end join
    `CHK("13.5.2-ref-local-visible-during-call", mid == 1 && loc == 2)
  endtask
  initial caller();
endmodule
//@rule 13.5.2-ref-local-wait-on-formal
module r_13_5_2_ref_local_wait_on_formal;
  task automatic waiter(ref bit f, ref int g); wait (f); g = 1; endtask
  task automatic caller;
    bit flag = 0; int got = 0;
    fork waiter(flag, got); begin #3 flag = 1; end join
    `CHK("13.5.2-ref-local-wait-on-formal", got == 1)
  endtask
  initial caller();
endmodule
//@rule 13.5.2-ref-local-same-twice
module r_13_5_2_ref_local_same_twice;
  function automatic void f(ref int a, ref int b); a = 5; b = b + 1; endfunction
  function automatic int caller;
    int v = 1; f(v, v); return v;
  endfunction
  initial `CHK("13.5.2-ref-local-same-twice", caller() == 6)
endmodule
//@rule 13.5.2-ref-queue-elem-live
module r_13_5_2_ref_queue_elem_live;
  int q[$] = '{1, 2, 3}; int mid = -1;
  task automatic t(ref int r); r = 10; #2 r += 5; endtask
  initial begin
    fork t(q[1]); begin #1 mid = q[1]; end join
    `CHK("13.5.2-ref-queue-elem-live", mid == 10 && q[1] == 15)
  end
endmodule
//@rule 13.5.2-ref-queue-elem-follows-insert
module r_13_5_2_ref_queue_elem_follows_insert;
  int q[$] = '{1, 2, 3};
  task automatic t(ref int r); #2 r = 99; endtask
  initial begin
    fork t(q[1]); begin #1 q.push_front(0); end join
    `CHK("13.5.2-ref-queue-elem-follows-insert", q.size() == 4 && q[2] == 99 && q[1] == 1)
  end
endmodule
//@rule 13.5.2-ref-queue-elem-outdated-delete
module r_13_5_2_ref_queue_elem_outdated_delete;
  int q[$] = '{1, 2, 3}; int seen = -1;
  task automatic t(ref int r); #2 r = 99; seen = r; endtask
  initial begin
    fork t(q[1]); begin #1 q.delete(1); end join
    `CHK("13.5.2-ref-queue-elem-outdated-delete", q.size() == 2 && q[0] == 1 && q[1] == 3 && seen == 99)
  end
endmodule
//@rule 13.5.2-ref-dyn-elem-outdated-resize
module r_13_5_2_ref_dyn_elem_outdated_resize;
  int d[] = new[3]; int seen = -1;
  task automatic t(ref int r); r = 7; #2 r = 99; seen = r; endtask
  initial begin
    fork t(d[1]); begin #1 d = new[5]; end join
    `CHK("13.5.2-ref-dyn-elem-outdated-resize", d.size() == 5 && d[1] == 0 && seen == 99)
  end
endmodule
//@rule 13.5.2-ref-assoc-elem-live
module r_13_5_2_ref_assoc_elem_live;
  int a[string]; int mid = -1;
  task automatic t(ref int r); r = 4; #2 r = 5; endtask
  initial begin
    a["k"] = 0;
    fork t(a["k"]); begin #1 mid = a["k"]; end join
    `CHK("13.5.2-ref-assoc-elem-live", mid == 4 && a["k"] == 5)
  end
endmodule
//@rule 13.5.2-ref-class-method
module r_13_5_2_ref_class_method;
  class C;
    task automatic t(ref int r); r = 1; #2 r = 2; endtask
    function void inc(ref int r); r++; endfunction
  endclass
  int v = 0; int mid = -1; C c = new;
  initial begin
    fork c.t(v); begin #1 mid = v; end join
    c.inc(v);
    `CHK("13.5.2-ref-class-method", mid == 1 && v == 3)
  end
endmodule
//@rule 13.5.2-ref-class-method-wait
module r_13_5_2_ref_class_method_wait;
  class C;
    task automatic w(ref bit f); wait (f); endtask
  endclass
  bit flag = 0; int done = 0; C c = new;
  initial begin
    fork begin c.w(flag); done = 1; end begin #3 flag = 1; end join
    `CHK("13.5.2-ref-class-method-wait", done == 1 && $time == 3)
  end
endmodule
//@rule 13.5.2-ref-package-function
package pk;
  int g = 0;
  task automatic t(ref int r); r = 1; #2 r = 2; endtask
  function automatic void inc(ref int r); r++; endfunction
endpackage
module r_13_5_2_ref_package_function;
  int v = 0; int mid = -1;
  initial begin
    fork pk::t(v); begin #1 mid = v; end join
    pk::inc(v);
    `CHK("13.5.2-ref-package-function", mid == 1 && v == 3)
  end
endmodule
//@rule 13.5.2-ref-package-var
module r_13_5_2_ref_package_var;
  int mid = -1;
  initial begin
    fork pk::t(pk::g); begin #1 mid = pk::g; end join
    pk::inc(pk::g);
    `CHK("13.5.2-ref-package-var", mid == 1 && pk::g == 3)
  end
endmodule
//@rule 13.5.2-ref-local-recursive-frames
module r_13_5_2_ref_local_recursive_frames;
  function automatic void inc(ref int x); x++; endfunction
  function automatic int rec(int n);
    int acc = n * 100;
    if (n > 0) begin int r = rec(n - 1); inc(acc); return acc + r; end
    inc(acc); return acc;
  endfunction
  initial `CHK("13.5.2-ref-local-recursive-frames", rec(2) == 201 + 101 + 1)
endmodule
//@rule 13.5.2-ref-local-loop-fresh-variable
module r_13_5_2_ref_local_loop_fresh_variable;
  int sum = 0;
  task automatic add_later(ref int x, input int d); #d sum += x; endtask
  task automatic caller;
    for (int i = 1; i <= 3; i++) begin
      int x = i * 10;
      fork add_later(x, i); join_none
      x = x + 1;
    end
    #10;
  endtask
  initial begin caller(); `CHK("13.5.2-ref-local-loop-fresh-variable", sum == 11 + 21 + 31) end
endmodule
//@rule 13.5.2-ref-local-aggregate-parts
module r_13_5_2_ref_local_aggregate_parts;
  typedef struct { int f; int g [2]; } s_t;
  function automatic void set(ref int x, input int v); x = v; endfunction
  function automatic bit caller;
    s_t s; int arr [3]; logic [7:0] vec;
    set(s.f, 3); set(s.g[1], 4); set(arr[2], 9);
    return s.f == 3 && s.g[1] == 4 && arr[2] == 9;
  endfunction
  initial `CHK("13.5.2-ref-local-aggregate-parts", caller())
endmodule
//@rule 13.5.2-ref-local-passed-on
module r_13_5_2_ref_local_passed_on;
  function automatic void inc(ref int x); x++; endfunction
  task automatic mid(ref int y); inc(y); #2 inc(y); endtask
  task automatic caller;
    int v = 5;
    fork mid(v); begin #1 `CHK("13.5.2-ref-local-passed-on/a", v == 6) end join
    `CHK("13.5.2-ref-local-passed-on/b", v == 7)
  endtask
  initial caller();
endmodule
//@rule 13.5.2-ref-local-string-and-real
module r_13_5_2_ref_local_string_and_real;
  function automatic void app(ref string s, ref real r); s = {s, "x"}; r = r * 2.0; endfunction
  function automatic bit caller;
    string s = "a"; real r = 1.5;
    app(s, r); app(s, r);
    return s == "axx" && r == 6.0;
  endfunction
  initial `CHK("13.5.2-ref-local-string-and-real", caller())
endmodule
