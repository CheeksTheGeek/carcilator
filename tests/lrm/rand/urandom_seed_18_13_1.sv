// LRM 18.13.1: $urandom(seed) returns the same value for the same seed, whatever was drawn before.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
module t;
  int unsigned a, b, c, d;
  initial begin
    a = $urandom(42); void'($urandom); void'($urandom); b = $urandom(42);
    chk("18.13.1.seeded-value-repeats", a == b);
    c = $urandom(43); d = $urandom(44);
    chk("18.13.1.seed-differs", c != a || d != a);
    $finish;
  end
endmodule
