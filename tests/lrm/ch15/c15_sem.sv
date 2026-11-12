// LRM 15.3: semaphores
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE keys
module t;
  semaphore s0, s3, sn; int r;
  initial begin
    s0 = new;
    chk("15.3.1.default-zero-keys", s0.try_get() == 0);
    s3 = new(3);
    chk("15.3.4.try_get-default-1", s3.try_get() > 0);
    chk("15.3.4.try_get-n", s3.try_get(2) > 0);
    chk("15.3.4.try_get-insufficient", s3.try_get() == 0);
    s3.put(5);
    chk("15.3.2.put-n", s3.try_get(5) > 0);
    s3.put();
    chk("15.3.2.put-default-1", s3.try_get() > 0);
    s3.put(2);
    chk("15.3.1.exceed-initial", s3.try_get(2) > 0 && s3.try_get() == 0);
    sn = new(-2);
    chk("15.3.1.negative-initial-blocks", sn.try_get() == 0);
    sn.put(2);
    chk("15.3.1.negative-initial-after-put", sn.try_get() == 0);
    sn.put(1);
    chk("15.3.1.negative-initial-positive", sn.try_get() > 0);
    $finish;
  end
endmodule
//// PROBE blocking_get
module t;
  semaphore s0; int got;
  initial begin
    s0 = new(0);
    got = 0;
    fork begin s0.get(); got = 1; end join_none
    #1 chk("15.3.3.get-blocks", got == 0);
    s0.put();
    #1 chk("15.3.3.get-unblocks", got == 1);
    got = 0;
    fork begin s0.get(3); got = 1; end join_none
    #1 s0.put(2); #1 chk("15.3.3.get-n-needs-n", got == 0);
    s0.put(1); #1 chk("15.3.3.get-n-gets-n", got == 1);
    $finish;
  end
endmodule
//// PROBE fifo
module t;
  semaphore order; int seq[$];
  initial begin
    order = new(0);
    fork begin order.get(); seq.push_back(1); end join_none
    #1;
    fork begin order.get(); seq.push_back(2); end join_none
    #1;
    fork begin order.get(); seq.push_back(3); end join_none
    #1;
    order.put(); #1; order.put(); #1; order.put(); #1;
    chk("15.3.3.fifo-waiters", seq.size() == 3 && seq[0] == 1 && seq[1] == 2 && seq[2] == 3);
    $finish;
  end
endmodule
//// PROBE fifo_head
module t;
  semaphore q; int a, b;
  initial begin
    q = new(0); a = 0; b = 0;
    fork begin q.get(2); a = 1; end join_none
    #1;
    fork begin q.get(1); b = 1; end join_none
    #1 q.put(1); #1;
    chk("15.3.3.fifo-head-blocks-later", a == 0 && b == 0);
    q.put(1); #1;
    chk("15.3.3.fifo-head-served-first", a == 1);
    $finish;
  end
endmodule
//// PROBE handle
module t;
  semaphore z, s3;
  initial begin
    s3 = new(1);
    chk("15.3.null-handle", z == null);
    z = s3; chk("15.3.handle-copy", z == s3);
    z.get(); chk("15.3.handle-shares-bucket", s3.try_get() == 0);
    $finish;
  end
endmodule
//// PROBE negative_put
// LOG 15.3.2.negative-put-error (Error|ERROR|error)
module t;
  semaphore s;
  initial begin
    s = new(1);
    s.put(-1);                                                    // shall result in an error (run-time)
    $display("after-negative-put");
    $finish;
  end
endmodule
//// PROBE derive
module t;
  class my_sem extends semaphore; function new(); super.new(2); endfunction endclass
  my_sem m;
  initial begin
    m = new;
    chk("15.2.semaphore-is-class-derivable", m.try_get(2) > 0);
    $finish;
  end
endmodule
//// PROBE derive_implicit
module t;
  class my_sem extends semaphore; int extra = 7; endclass
  class my_mb extends mailbox #(int);
    function new(); super.new(1); endfunction
    function int twice(); int v; void'(try_get(v)); return 2 * v; endfunction
  endclass
  my_sem m; my_mb mb;
  initial begin
    m = new;
    chk("15.2.derived-implicit-ctor-zero-keys", m.try_get(1) == 0 && m.extra == 7);
    m.put(3);
    chk("15.2.derived-semaphore-put-get", m.try_get(3) > 0 && m.try_get(1) == 0);
    mb = new;
    mb.put(4);
    chk("15.4.derived-mailbox-bound-and-method", mb.try_put(5) == 0 && mb.twice() == 8);
    $finish;
  end
endmodule
//// PROBE redefine_in_scope
module t;
  class semaphore; int mine = 7; endclass                        // a class of the same name in a scope other than std
  semaphore u; std::semaphore s;
  initial begin
    u = new; s = new(2);
    chk("15.3.user-class-shadows-std-semaphore", u.mine == 7);
    s.get(2); chk("15.3.std-semaphore-still-reachable", s.try_get(1) == 0);
    $finish;
  end
endmodule
