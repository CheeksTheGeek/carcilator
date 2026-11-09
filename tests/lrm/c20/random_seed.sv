`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  integer seed, seed2, a, b, i; int r; bit ok; int lo, hi; real f;
  int n[10];
  initial begin
    seed = 5; seed2 = 5;
    a = $random(seed); b = $random(seed2);
    `CHK("20.14.random-seed-deterministic", a == b && seed == seed2)
    `CHK("20.14.random-seed-updated", seed != 5)
    a = $random(seed); b = $random(seed2);
    `CHK("20.14.random-seq-deterministic", a == b)
    ok = 1;
    for (i = 0; i < 200; i++) begin r = $urandom_range(10, 3); if (r < 3 || r > 10) ok = 0; end
    ok = 1;
    for (i = 0; i < 50; i++) begin r = $urandom_range(3, 10); if (r < 3 || r > 10) ok = 0; end
    ok = 1;
    for (i = 0; i < 50; i++) begin r = $urandom_range(7); if (r < 0 || r > 7) ok = 0; end
    `CHK("20.14.urandom-seed-repeatable", $urandom(99) == $urandom(99))
    ok = 1; seed = 1;
    for (i = 0; i < 100; i++) begin r = $dist_uniform(seed, 5, 9); if (r < 5 || r > 9) ok = 0; end
    `CHK("20.14.dist_uniform-bounds", ok)
    seed = 1; r = $dist_normal(seed, 100, 10);
    `CHK("20.14.dist_normal-plausible", r > 40 && r < 160)
    seed = 1; r = $dist_exponential(seed, 10);
    `CHK("20.14.dist_exponential-nonneg", r >= 0)
    seed = 1; r = $dist_poisson(seed, 5);
    `CHK("20.14.dist_poisson-nonneg", r >= 0)
    seed = 1; r = $dist_chi_square(seed, 5);
    `CHK("20.14.dist_chi_square-nonneg", r >= 0)
    seed = 1; r = $dist_t(seed, 5);
    seed = 1; r = $dist_erlang(seed, 5, 4);
    `CHK("20.14.dist_erlang-nonneg", r >= 0)
    // $urandom_range with min==max
    // $random without seed returns negative values sometimes
    ok = 0; for (i = 0; i < 200; i++) if ($random < 0) ok = 1;
    $finish;
  end
endmodule
