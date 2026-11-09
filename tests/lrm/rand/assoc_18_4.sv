// LRM 18.4 / 18.5.8: random associative arrays. The elements are solved in key order; no element
// is added or removed (the size stays what it was), and `a[key]` / `foreach (a[i])` constrain them.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
typedef enum { RED, GREEN, YELLOW } color_t;
class A;
  rand int unsigned byint[int];
  rand bit [7:0] bystr[string];
  rand bit [7:0] bycolor[color_t];
  rand int unsigned sz[string];
  constraint c1 { foreach (byint[i]) byint[i] inside {10, 20, 30, 40, 50}; }
  constraint c2 { bystr["Alice"] == 35; bystr["Bob"] inside {50, 60}; bystr["Charlie"] > 25; }
  constraint c3 { foreach (bycolor[i]) bycolor[i] == 4; }
  constraint c4 { sz.size() == 2; sz["x"] < sz["y"]; sz["y"] < 5; }
  function new();
    byint = '{1: 0, 8: 0, 7: 0};
    bystr = '{"Alice": 25, "Bob": 50, "Charlie": 45};
    bycolor = '{RED: 5, GREEN: 10, YELLOW: 15};
    sz = '{"x": 100, "y": 200};
  endfunction
endclass
module t;
  A a = new;
  bit ok_each, ok_str, ok_enum, ok_size, ok_keys, ok_vary;
  int unsigned first;
  initial begin
    ok_each = 1; ok_str = 1; ok_enum = 1; ok_size = 1; ok_keys = 1; ok_vary = 0;
    first = 0;
    for (int n = 0; n < 20; n++) begin
      if (!a.randomize()) begin ok_each = 0; break; end
      foreach (a.byint[i]) if (!(a.byint[i] inside {10, 20, 30, 40, 50})) ok_each = 0;
      if (a.bystr["Alice"] != 35 || !(a.bystr["Bob"] inside {50, 60}) || a.bystr["Charlie"] <= 25) ok_str = 0;
      foreach (a.bycolor[i]) if (a.bycolor[i] != 4) ok_enum = 0;
      if (!(a.sz["x"] < a.sz["y"] && a.sz["y"] < 5)) ok_size = 0;
      if (a.byint.size() != 3 || !a.byint.exists(1) || !a.byint.exists(8) || !a.byint.exists(7) ||
          a.bystr.size() != 3 || a.sz.size() != 2 || a.bycolor.size() != 3) ok_keys = 0;
      if (n == 0) first = a.byint[1] + a.byint[7] * 100 + a.byint[8] * 10000;
      else if (first != a.byint[1] + a.byint[7] * 100 + a.byint[8] * 10000) ok_vary = 1;
    end
    chk("18.5.8.assoc-foreach-inside", ok_each);
    chk("18.5.assoc-constant-string-keys", ok_str);
    chk("18.5.8.assoc-enum-keys", ok_enum);
    chk("18.4.assoc-size-and-key-lookup", ok_size);
    chk("18.4.assoc-keys-and-size-unchanged", ok_keys);
    chk("18.4.assoc-elements-vary", ok_vary);
    $finish;
  end
endmodule
