// LRM 18.4 / 18.5.8: the loop variable of `foreach (a[i])` over an associative array is its key; a
// constraint may use it as a value (`a[i] == i * 2`, `i > 3`). The keys are state, not random.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
class C;
  rand int a[int];
  rand bit [7:0] b[bit [7:0]];
  bit gate;
  constraint c {
    foreach (a[i]) a[i] == i * 2;
    foreach (b[j]) b[j] > j;
    foreach (a[i]) if (gate) i > 6;
  }
  function new();
    a = '{5: 0, 9: 0, 20: 0};
    b = '{3: 0, 100: 0};
  endfunction
endclass
module t;
  C o = new;
  bit ok, good;
  initial begin
    good = 1;
    repeat (10) begin
      ok = o.randomize();
      good &= ok && o.a[5] == 10 && o.a[9] == 18 && o.a[20] == 40 && o.b[3] > 3 && o.b[100] > 100;
    end
    chk("18.4.assoc-key-as-value", good);
    o.gate = 1;
    ok = o.randomize();
    chk("18.4.assoc-key-state-constraint-false", !ok);
    o.a.delete(5);
    ok = o.randomize();
    chk("18.4.assoc-key-state-constraint-true", ok && o.a[9] == 18 && o.a.size() == 2);
    $finish;
  end
endmodule
