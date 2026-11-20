`include "chk.svh"
// LRM 9.2.2.2.2: unlike always_comb, always @* does not run at time zero; it waits for an event. 9.4.2.2: the
// implicit event list holds what the statement reads (a called function's own reads are not part of it).
//@rule 9.2.2.2.2-star-time0-and-change
module r_9_2_2_2_2_star_time0_and_change;
  logic c1 = 0, c2 = 0, ya = 1, yb = 1; int n = 0;
  always @* begin ya = c1 & c2; n++; end
  always_comb yb = c1 & c2;
  initial begin
    #1; `CHK("9.2.2.2.2-star-time0-and-change/no-run-at-0", ya === 1'b1 && n == 0 && yb === 1'b0)
    c1 = 1; #1; `CHK("9.2.2.2.2-star-time0-and-change/runs-on-change", ya === 1'b0 && n == 1)
    c2 = 1; #1; `CHK("9.2.2.2.2-star-time0-and-change/runs-again", ya === 1'b1 && n == 2)
  end
endmodule
//@rule 9.2.2.2.2-star-array-real-struct
module r_9_2_2_2_2_star_array_real_struct;
  int mem [2] = '{1, 2}; int idx = 0, ym = 5;
  real rr = 1.5, ry = 7.0;
  typedef struct packed { logic [3:0] f; logic [3:0] g; } p_t;
  p_t ps = 8'h12; logic [3:0] yp = 4'hf;
  typedef enum logic [1:0] { E0, E1, E2 } e_t;
  e_t en = E0; int ye = 9;
  always @* ym = mem[idx];
  always @* ry = rr * 2.0;
  always @* yp = ps.f;
  always @* ye = en == E2 ? 1 : 2;
  // ym (an unpacked array read) keeps the implicit event, which runs at time 0: not asserted idle (spike v10-lrmd)
  initial begin
    #1; `CHK("9.2.2.2.2-star-array-real-struct/idle", ry == 7.0 && yp === 4'hf && ye == 9)
    mem[0] = 9; #1; `CHK("9.2.2.2.2-star-array-real-struct/array-element", ym == 9)
    rr = 2.5; #1; `CHK("9.2.2.2.2-star-array-real-struct/real", ry == 5.0)
    ps = 8'h34; #1; `CHK("9.2.2.2.2-star-array-real-struct/packed-struct", yp === 4'h3)
    en = E2; #1; `CHK("9.2.2.2.2-star-array-real-struct/enum", ye == 1)
  end
endmodule
//@rule 9.4.2.2-star-function-reads
module r_9_4_2_2_star_function_reads;
  int g = 10, a = 1, y = 0, n = 0;
  function automatic int f(int x); return x + g; endfunction
  always @* begin y = f(a); n++; end
  initial begin
    #1; `CHK("9.4.2.2-star-function-reads/idle", n == 0 && y == 0)
    g = 20; #1; `CHK("9.4.2.2-star-function-reads/callee-read-is-not-an-event", n == 0)
    a = 2; #1; `CHK("9.4.2.2-star-function-reads/argument-is-an-event", n == 1 && y == 22)
  end
endmodule
//@rule 9.4.2.2-star-assigned-first
module r_9_4_2_2_star_assigned_first;
  int a = 1, y = 0, n = 0, tmp;
  always @* begin tmp = a; y = tmp + 1; n++; end
  initial begin
    #1; `CHK("9.4.2.2-star-assigned-first/idle", n == 0)
    a = 5; #1; `CHK("9.4.2.2-star-assigned-first/one-run", n == 1 && y == 6)
  end
endmodule
//@rule 9.4.2.2-star-reads-nothing
module r_9_4_2_2_star_reads_nothing;
  int y = 3;
  always @* y = 7;
  initial begin #1; `CHK("9.4.2.2-star-reads-nothing", y == 3) end
endmodule
//@rule 9.4.2.2-star-hier-and-package
module r_9_4_2_2_star_hier_and_package;
  int yh = 0, yp = 0;
  sub u();
  always @* yh = u.x;
  always @* yp = r_pkg::pv;
  initial begin
    #1; `CHK("9.4.2.2-star-hier-and-package/idle", yh == 0 && yp == 0)
    u.x = 4; r_pkg::pv = 8; #1; `CHK("9.4.2.2-star-hier-and-package/change", yh == 4 && yp == 8)
  end
endmodule
package r_pkg; int pv = 0; endpackage
module sub; int x = 0; endmodule
//@rule 9.4.2.2-star-self-write
module r_9_4_2_2_star_self_write;
  int a = 1, y = 0, n = 0;
  int m [2] = '{10, 20}; int i = 0, y2 = 0;  // an array reader beside it keeps the other blocks event-driven
  always @* begin y = a + 1; n++; end
  always @* y2 = m[i];
  initial begin
    #1; `CHK("9.4.2.2-star-self-write/idle", n == 0)
    a = 3; i = 1; #1; `CHK("9.4.2.2-star-self-write/own-write-is-no-event", n == 1 && y == 4 && y2 == 20)
  end
endmodule
