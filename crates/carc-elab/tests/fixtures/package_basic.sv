// Packages: variables, functions, tasks, imports, package-to-package calls, $unit items.
function automatic int unit_twice(int x);
  return x * 2;
endfunction

package pa;
  int counter = 5;
  localparam int K = 3;
  typedef enum logic [1:0] {A, B, C} e_t;
  function automatic int bump(int by);
    counter = counter + by;
    return counter;
  endfunction
  task automatic add_to(inout int v, input int d);
    v = v + d + K;
  endtask
endpackage

package pb;
  import pa::*;
  int hist[3];
  function automatic int combo(int x);
    hist[x % 3] = bump(x);
    return hist[x % 3] + K;
  endfunction
endpackage

module t;
  import pb::*;
  import pa::bump;
  int local_v;
  initial begin
    $display("start %0d", pa::counter);
    $display("bump %0d", bump(2));
    $display("combo %0d", combo(4));
    $display("hist %0d %0d %0d", pb::hist[0], pb::hist[1], pb::hist[2]);
    local_v = 10;
    pa::add_to(local_v, 1);
    $display("task %0d", local_v);
    pa::counter = 100;
    $display("unit %0d %0d", unit_twice(21), pa::counter);
    $display("enum %0d", pa::C);
    $finish;
  end
endmodule
