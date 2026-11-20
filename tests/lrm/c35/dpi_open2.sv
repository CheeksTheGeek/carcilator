`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  import "DPI-C" function int c_obounds(input int a []);
  import "DPI-C" function void c_ofill(output int a []);
  import "DPI-C" function void c_oinc(inout int a []);
  import "DPI-C" function real c_orsum(input real a []);
  import "DPI-C" function int c_o2d(input int a [][]);
  int d[3:1] = '{7, 8, 9};
  int f[4];
  int dy[]; 
  int inc[2:0] = '{1, 2, 3};
  real r[2] = '{1.5, 2.25};
  int g[2][3] = '{'{1, 2, 3}, '{4, 5, 6}};
  initial begin
    `CHK("35.5.open-array-bounds-descending", c_obounds(d) == 3 * 1000 + 1 * 100 + 3)
    c_ofill(f);
    `CHK("35.5.open-array-output", f[0] == 0 && f[1] == 10 && f[2] == 20 && f[3] == 30)
    c_oinc(inc);
    `CHK("35.5.open-array-inout-descending", inc[2] == 2 && inc[1] == 3 && inc[0] == 4)
    `CHK("35.5.open-array-real-elements", c_orsum(r) == 3.75)
    dy = new[2]; dy[0] = 5; dy[1] = 6;
    `CHK("35.5.open-array-dynamic-actual", c_obounds(dy) == 2 * 1000 + 9 * 100 + 2)
    `CHK("35.5.open-array-2d", c_o2d(g) == 2 * 10000 + 3 * 100 + 6)
    $finish;
  end
endmodule
