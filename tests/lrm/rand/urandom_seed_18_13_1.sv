// LRM 18.13.1: $urandom(seed) returns the same value for the same seed, whatever was drawn before.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
module t;
  int unsigned a, b, c, d, x, y;
  initial begin
    a = $urandom(42); void'($urandom); void'($urandom); b = $urandom(42);
    chk("18.13.1.seeded-value-repeats", a == b);
    c = $urandom(43); d = $urandom(44);
    chk("18.13.1.seed-differs", c != a || d != a);
    // the seeded call has a generator of its own: the thread's stream goes on undisturbed
    process::self().srandom(5); x = $urandom;
    process::self().srandom(5); void'($urandom(9)); y = $urandom;
    chk("18.13.1.thread-stream-undisturbed", x == y);
    $finish;
  end
endmodule
