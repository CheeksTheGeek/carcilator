`include "chk.svh"
//@rule 6.21-static-default
module r_6_21_static_default;
  function int cnt(); int c = 0; c++; return c; endfunction
  int a, b;
  initial begin a = cnt(); b = cnt(); `CHK("6.21-static-default", a == 1 && b == 2) end
endmodule
//@rule 6.21-automatic-func
module r_6_21_automatic_func;
  function automatic int cnt(); int c = 0; c++; return c; endfunction
  int a, b;
  initial begin a = cnt(); b = cnt(); `CHK("6.21-automatic-func", a == 1 && b == 1) end
endmodule
//@rule 6.21-automatic-recursion
module r_6_21_automatic_recursion;
  function automatic int fact(int n); if (n <= 1) return 1; else return n * fact(n - 1); endfunction
  initial `CHK("6.21-automatic-recursion", fact(5) == 120 && fact(1) == 1)
endmodule
//@rule 6.21-static-in-automatic
module r_6_21_static_in_automatic;
  function automatic int f(); static int s = 10; s++; return s; endfunction
  int a, b;
  initial begin a = f(); b = f(); `CHK("6.21-static-in-automatic", a == 11 && b == 12) end
endmodule
//@rule 6.21-automatic-in-static
module r_6_21_automatic_in_static;
  function int f(); automatic int s = 10; s++; return s; endfunction
  int a, b;
  initial begin a = f(); b = f(); `CHK("6.21-automatic-in-static", a == 11 && b == 11) end
endmodule
//@rule 6.21-task-automatic
module r_6_21_task_automatic;
  task automatic t(output int o); int c = 5; c++; o = c; endtask
  int a, b;
  initial begin t(a); t(b); `CHK("6.21-task-automatic", a == 6 && b == 6) end
endmodule
//@rule 6.21-static-init-once
module r_6_21_static_init_once;
  int calls = 0;
  function int f(); int v = 100; v++; return v; endfunction
  int a, b, c;
  initial begin a = f(); b = f(); c = f(); `CHK("6.21-static-init-once", a == 101 && b == 102 && c == 103) end
endmodule
//@rule 6.21-loop-automatic-block
module r_6_21_loop_automatic_block;
  int sum = 0;
  initial begin
    for (int i = 0; i < 3; i++) begin
      automatic int k = i * 2;
      sum += k;
    end
    `CHK("6.21-loop-automatic-block", sum == 6)
  end
endmodule
//@rule 6.21-for-loop-static-init-block
module r_6_21_for_static_block;
  int sum = 0;
  initial begin
    for (int i = 0; i < 3; i++) begin
      static int k = 10;
      k++;
      sum += k;
    end
    `CHK("6.21-for-loop-static-init-block", sum == 36)
  end
endmodule
//@rule 6.21-automatic-block-init-each
module r_6_21_automatic_block_init_each;
  int sum = 0;
  initial begin
    for (int i = 0; i < 3; i++) begin : blk
      automatic int k = 10;
      k++;
      sum += k;
    end
    `CHK("6.21-automatic-block-init-each", sum == 33)
  end
endmodule
//@rule 6.21-static-init-block-retains
module r_6_21_static_init_block_retains;
  int sum = 0;
  initial begin
    for (int i = 0; i < 3; i++) begin : blk
      static int k = 10;
      k++;
      sum += k;
    end
    `CHK("6.21-static-init-block-retains", sum == 11 + 12 + 13)
  end
endmodule
//@rule 6.21-module-automatic-lifetime
module automatic r_6_21_module_automatic_lifetime;
  function int cnt(); int c = 0; c++; return c; endfunction
  int a, b;
  initial begin a = cnt(); b = cnt(); `CHK("6.21-module-automatic-lifetime", a == 1 && b == 1) end
endmodule
//@rule 6.21-hier-ref-static
module r_6_21_hier_ref_static;
  function int f(); static int hits = 0; hits++; return hits; endfunction
  initial begin void'(f()); void'(f()); `CHK("6.21-hier-ref-static", f.hits == 2) end
endmodule
//@rule 6.21-automatic-fork-capture
module r_6_21_automatic_fork_capture;
  int r[3];
  initial begin
    for (int i = 0; i < 3; i++) begin
      automatic int j = i;
      fork r[j] = j * 10; join_none
    end
    #1 `CHK("6.21-automatic-fork-capture", r[0] == 0 && r[1] == 10 && r[2] == 20)
  end
endmodule
//@rule 6.21-fork-loop-var-capture
module r_6_21_fork_loop_var_capture;
  int r[3];
  initial begin
    for (int i = 0; i < 3; i++) begin
      fork r[i] = i * 10; join_none
    end
    #1 `CHK("6.21-fork-loop-var-capture", r[0] == 0 && r[1] == 10 && r[2] == 20)
  end
endmodule
//@neg 6.21-automatic-continuous-assign
module n; function automatic int f(); automatic int v = 1; return v; endfunction
  logic [1:0] q; initial begin automatic int a = 1; end assign q = a; endmodule
