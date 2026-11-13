// LRM 18.12: std::randomize of an associative array randomizes the value of every existing element.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE std_randomize_assoc
module t;
  int assoc_int[int];
  bit [7:0] assoc_byte[string];
  bit [69:0] assoc_wide[int];
  int ok, nz, before_n;
  initial begin
    assoc_int[0] = 0; assoc_int[1] = 0; assoc_int[2] = 0;
    ok = std::randomize(assoc_int);
    chk("18.12.assoc-randomize-succeeds", ok == 1);
    chk("18.12.assoc-keys-unchanged", assoc_int.size() == 3 && assoc_int.exists(0) && assoc_int.exists(1) && assoc_int.exists(2));
    assoc_byte["a"] = 0; assoc_byte["b"] = 0; assoc_byte["c"] = 0;
    ok = std::randomize(assoc_byte);
    chk("18.12.assoc-string-keys", ok == 1 && assoc_byte.size() == 3);
    for (int i = 0; i < 8; i++) begin assoc_int[0] = 0; assoc_int[1] = 0; void'(std::randomize(assoc_int)); if (assoc_int[0] != 0) nz++; if (assoc_int[1] != 0) nz++; end
    chk("18.12.assoc-values-are-random", nz >= 12);
    assoc_wide[5] = 0;
    void'(std::randomize(assoc_wide));
    chk("18.12.assoc-wide-element-uses-all-bits", assoc_wide[5][69:40] != 0 && assoc_wide[5][39:0] != 0);
    $finish;
  end
endmodule
//// PROBE dist_random_item
module t;
  class R; rand bit [3:0] x; rand bit [3:0] y;
    constraint cy { y inside {[1:2]}; }
    constraint c { x dist { y :/ 90, 9 :/ 10 }; }
  endclass
  R r = new; int ny, n9, no, ok = 1;
  initial begin
    for (int i = 0; i < 1000; i++) begin
      ok &= r.randomize();
      if (r.x == 9) n9++; else if (r.x == r.y) ny++; else no++;
    end
    chk("18.5.4.dist-item-random-variable-is-a-member", ok == 1 && no == 0);
    chk("18.5.4.dist-item-random-variable-weight-90", ny > 840 && ny < 960);
    chk("18.5.4.dist-constant-item-weight-10", n9 > 40 && n9 < 160);
    $finish;
  end
endmodule
