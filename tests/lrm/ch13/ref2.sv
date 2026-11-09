`include "chk.svh"
//@rule 13.5.2-ref-index-bound-at-call
module r_13_5_2_ref_index_bound_at_call;
  int a [4]; int i = 1; int seen;
  task automatic t(ref int r); #2 seen = r; r = r + 10; endtask
  initial begin
    a[1] = 5; a[2] = 6;
    fork t(a[i]); join_none
    #1 i = 2; a[1] = 7;
    #2 `CHK("13.5.2-ref-index-bound-at-call", seen == 7 && a[1] == 17 && a[2] == 6)
  end
endmodule
//@rule 13.5.2-ref-passed-on
module r_13_5_2_ref_passed_on;
  int v = 0;
  function automatic void inc(ref int x); x++; endfunction
  function automatic void inc2(ref int y); inc(y); inc(y); endfunction
  task automatic rec(ref int z, input int n); if (n > 0) begin inc2(z); rec(z, n - 1); end endtask
  initial begin rec(v, 3); `CHK("13.5.2-ref-passed-on", v == 6) end
endmodule
//@rule 13.5.2-ref-with-output
module r_13_5_2_ref_with_output;
  int v = 1, o = 0;
  task automatic t(ref int r, output int q, input int d); r += d; q = r * 2; endtask
  initial begin t(v, o, 4); `CHK("13.5.2-ref-with-output", v == 5 && o == 10) end
endmodule
//@rule 13.5.2-ref-struct-field-array
module r_13_5_2_ref_struct_field_array;
  typedef struct { int f; int g [2]; } s_t;
  s_t s; int m [2][3];
  function automatic void set(ref int x, input int v); x = v; endfunction
  initial begin set(s.f, 3); set(s.g[1], 4); set(m[1][2], 9);
    `CHK("13.5.2-ref-struct-field-array", s.f == 3 && s.g[1] == 4 && m[1][2] == 9) end
endmodule
//@rule 13.5.2-ref-same-actual-twice
module r_13_5_2_ref_same_actual_twice;
  int v = 1;
  function automatic void f(ref int a, ref int b); a = 5; b = b + 1; endfunction
  initial begin f(v, v); `CHK("13.5.2-ref-same-actual-twice", v == 6) end
endmodule
//@rule 13.5.2-ref-in-fork-timing
module r_13_5_2_ref_in_fork_timing;
  int cnt = 0;
  task automatic bump(ref int c, input int d); #d c++; endtask
  initial begin
    fork bump(cnt, 1); bump(cnt, 2); bump(cnt, 3); join_none
    #1.5 `CHK("13.5.2-ref-in-fork-timing/a", cnt == 1)
    #2 `CHK("13.5.2-ref-in-fork-timing/b", cnt == 3)
  end
endmodule
//@rule 13.5.2-ref-wait-on-formal
module r_13_5_2_ref_wait_on_formal;
  bit flag = 0; int got = 0;
  task automatic waiter(ref bit f); wait (f); got = 1; endtask
  initial begin fork waiter(flag); join_none #3 flag = 1; #1 `CHK("13.5.2-ref-wait-on-formal", got == 1) end
endmodule
