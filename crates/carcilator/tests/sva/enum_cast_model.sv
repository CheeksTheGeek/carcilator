// `$cast(enum_var, integral)` (IEEE 1800-2023 6.24.2): assigns and returns 1 for a member of the
// enum, returns 0 and leaves the destination alone otherwise. The assertion tests use it in an
// `initial` block (`t_assert_basic`).
module t;
  typedef enum logic [2:0] {A = 3'd1, B = 3'd2, C = 3'd5} e_t;
  e_t e;
  int ok = 0, bad = 0, errors = 0;
  initial begin
    e = B;
    for (int i = 0; i < 8; i++) begin
      automatic e_t prev = e;  // automatic: a static initializer runs once, before time 0 (IEEE 1800-2023 6.21)
      if ($cast(e, i)) begin
        ok++;
        if (e != e_t'(i[2:0]) || !(i == 1 || i == 2 || i == 5)) errors++;
      end else begin
        bad++;
        if (e != prev || (i == 1 || i == 2 || i == 5)) errors++;
      end
    end
    if (ok == 3 && bad == 5 && errors == 0) $display("PASS");
    else $display("FAIL ok=%0d bad=%0d errors=%0d", ok, bad, errors);
    $finish;
  end
endmodule
