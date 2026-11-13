`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 21.2.1.6: %p prints a packed structure as an assignment pattern with named elements, and every
// other singular element "as it would unformatted" (decimal, x/z kept).
module t;
  typedef struct packed { logic [3:0] a; logic signed [3:0] b; } ps_t;
  typedef struct packed { ps_t p; bit [1:0] c; } nest_t;
  typedef struct { ps_t p; int x; string s; } us_t;
  typedef enum logic [1:0] {RED, GREEN, BLUE} col_t;
  ps_t ps = '{a: 4'hA, b: -4'sd3}; nest_t nt = '{p: ps, c: 2'd2}; us_t us = '{p: ps, x: 7, s: "q"};
  ps_t arr[2] = '{ps, ps}; int ia[3] = '{1, -2, 3}; int aa[string]; logic [3:0] v = 4'b10x1; ps_t q;
  col_t c = GREEN; real r = 2.5; logic [7:0] w8 = 8'hxx; logic [3:0] z4 = 4'bzzzz; string str;
  initial begin
    q = '{a: 4'b1x0z, b: 4'b0001}; aa["k"] = 5;
    `CHK("21.2.1.6.packed-struct", $sformatf("%p", ps) == "'{a:10, b:-3}")
    `CHK("21.2.1.6.packed-struct-nested", $sformatf("%p", nt) == "'{p:'{a:10, b:-3}, c:2}")
    `CHK("21.2.1.6.unpacked-struct-with-packed-member", $sformatf("%p", us) == "'{p:'{a:10, b:-3}, x:7, s:\"q\"}")
    `CHK("21.2.1.6.array-of-packed-struct", $sformatf("%p", arr) == "'{'{a:10, b:-3}, '{a:10, b:-3}}")
    `CHK("21.2.1.6.array-elements-decimal", $sformatf("%p", ia) == "'{1, -2, 3}")
    `CHK("21.2.1.6.assoc-array", $sformatf("%p", aa) == "'{\"k\":5}")
    `CHK("21.2.1.6.packed-struct-xz-members", $sformatf("%p", q) == "'{a:X, b:1}")
    `CHK("21.2.1.6.singular-x", $sformatf("%p", v) == "X")
    `CHK("21.2.1.6.singular-all-x", $sformatf("%p", w8) == "x")
    `CHK("21.2.1.6.singular-all-z", $sformatf("%p", z4) == "z")
    `CHK("21.2.1.6.singular-int", $sformatf("%p", 5) == "5")
    `CHK("21.2.1.6.singular-string", $sformatf("%p", "ab") == "\"ab\"")
    `CHK("21.2.1.6.singular-enum", $sformatf("%p", c) == "GREEN")
    `CHK("21.2.1.6.singular-real", $sformatf("%p", r) == "2.5")
    $swrite(str, "%p|%0d", ps, ps.a); `CHK("21.2.1.6.swrite", str == "'{a:10, b:-3}|10")
    `CHK("21.2.1.6.d-of-packed-struct-is-a-number", $sformatf("%0d", ps) == "173")
    $finish;
  end
endmodule
