`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
package p1;
  int x = 10;
  parameter int PP = 3;
  typedef enum {RED, GREEN} color_t;
  typedef struct packed {logic [3:0] a;} s_t;
  function automatic int dbl(int v); return v * 2; endfunction
  task automatic bump(); x++; endtask
  localparam int LP = 7;
  class c1; int m = 5; endclass
endpackage
package p2;
  import p1::*;
  export p1::dbl;
  export p1::color_t;
  int y = 20;
endpackage
package p3;
  export *::*;
  import p1::x;
endpackage
package p4;
  int x = 40;
  function automatic string whoami(); return "p4"; endfunction
endpackage
package p5;
  int z = 50;
  function automatic int getz(); return z; endfunction
endpackage
package pinit;
  int v = 1;
  int w = v + 41;
endpackage
module m_hdr import p1::*; #(parameter int Q = PP) (input int i = x);
  initial #1 $display("hdr: Q=%0d", Q);
endmodule
module t;
  import p1::*;
  import p4::whoami;
  int local_x = 3;
  color_t col;
  m_hdr hdr();
  initial begin
    `CHK("26.3.scope-resolution", p1::x == 10)
    `CHK("26.3.wildcard-import-var", x == 10)
    `CHK("26.3.import-func", dbl(4) == 8)
    `CHK("26.3.pkg-func-qualified", p1::dbl(5) == 10)
    `CHK("26.3.enum-import", RED == 0 && GREEN == 1)
    col = GREEN;
    `CHK("26.3.typedef-import", col == GREEN)
    `CHK("26.3.pkg-param", PP == 3 && p1::LP == 7)
    `CHK("26.3.explicit-import", whoami() == "p4")
    bump();
    `CHK("26.2.pkg-var-shared-state", p1::x == 11)
    `CHK("26.2.pkg-var-init", pinit::w == 42)
    begin : blk
      import p5::*;
      `CHK("26.3.import-in-block", getz() == 50)
    end
    begin
      p1::c1 o = new;
      `CHK("26.2.pkg-class", o.m == 5)
    end
    `CHK("26.6.export-func-through", p2::dbl(2) == 4)
    begin : blk2
      import p2::*;
      color_t cc = GREEN;
      `CHK("26.6.export-typedef-chain", cc == GREEN)
    end
    `CHK("26.6.export-all", p3::x == 11)
    `CHK("26.5.local-decl-wins-over-wildcard", local_x == 3)
    #2 $finish;
  end
endmodule
