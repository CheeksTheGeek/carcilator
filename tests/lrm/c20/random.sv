`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  integer a, b, i; int r; bit ok;
  initial begin
    `CHK("20.14.random-signed32", $bits($random) == 32 && $bits($urandom) == 32)
    ok = 1;
    for (i = 0; i < 200; i++) begin r = $urandom_range(10, 3); if (r < 3 || r > 10) ok = 0; end
    `CHK("20.14.urandom_range-bounds", ok)
    ok = 1;
    for (i = 0; i < 50; i++) begin r = $urandom_range(3, 10); if (r < 3 || r > 10) ok = 0; end
    `CHK("20.14.urandom_range-swapped", ok)
    ok = 1;
    for (i = 0; i < 50; i++) begin r = $urandom_range(7); if (r < 0 || r > 7) ok = 0; end
    `CHK("20.14.urandom_range-single-arg", ok)
    // $urandom_range with min==max
    `CHK("20.14.urandom_range-degenerate", $urandom_range(4, 4) == 4)
    // $random without seed returns negative values sometimes
    ok = 0; for (i = 0; i < 200; i++) if ($random < 0) ok = 1;
    `CHK("20.14.random-signed-values", ok)
    $finish;
  end
endmodule
