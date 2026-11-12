// LRM 15.4: mailboxes
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE basic
module t;
  mailbox mb; int i, j, k;
  initial begin
    mb = new;
    chk("15.4.2.num-empty", mb.num() == 0);
    mb.put(10); mb.put(20); mb.put(30);
    chk("15.4.2.num", mb.num() == 3);
    mb.get(i); mb.get(j);
    chk("15.4.3.fifo-order", i == 10 && j == 20);
    mb.peek(k);
    chk("15.4.7.peek-no-remove", k == 30 && mb.num() == 1);
    chk("15.4.8.try_peek-ok", mb.try_peek(k) > 0 && mb.num() == 1);
    chk("15.4.6.try_get-ok", mb.try_get(k) > 0 && k == 30);
    chk("15.4.6.try_get-empty", mb.try_get(k) == 0);
    chk("15.4.8.try_peek-empty", mb.try_peek(k) == 0);
    $finish;
  end
endmodule
//// PROBE bounded
module t;
  mailbox mbb; int i, j;
  initial begin
    mbb = new(2);
    chk("15.4.4.try_put-ok-1", mbb.try_put(1) > 0);
    chk("15.4.4.try_put-ok-2", mbb.try_put(2) > 0);
    chk("15.4.4.try_put-full", mbb.try_put(3) == 0);
    chk("15.4.3.num-bounded", mbb.num() == 2);
    begin
      int done = 0;
      fork begin mbb.put(3); done = 1; end join_none
      #1 chk("15.4.3.put-blocks-when-full", done == 0);
      mbb.get(i);
      #1 chk("15.4.3.put-unblocks", done == 1 && i == 1);
      mbb.get(i); mbb.get(j);
      chk("15.4.3.put-fifo-after-block", i == 2 && j == 3);
    end
    $finish;
  end
endmodule
//// PROBE blocking_get
module t;
  mailbox mb; int r;
  initial begin
    mb = new;
    begin
      int got = 0;
      fork begin mb.get(r); got = r; end join_none
      #1 chk("15.4.5.get-blocks-empty", got == 0);
      mb.put(77);
      #1 chk("15.4.5.get-unblocks", got == 77);
    end
    $finish;
  end
endmodule
//// PROBE peek_multi
module t;
  mailbox mb; int p1 = 0, p2 = 0, g1 = 0;
  initial begin
    mb = new;
    fork
      begin int x; mb.peek(x); p1 = x; end
      begin int x; mb.peek(x); p2 = x; end
      begin int x; mb.get(x); g1 = x; end
    join_none
    #1 mb.put(5);
    #1 chk("15.4.7.peek-unblocks-multiple", p1 == 5 && p2 == 5 && g1 == 5 && mb.num() == 0);
    $finish;
  end
endmodule
//// PROBE typeless
module t;
  mailbox mb; int i; string s;
  initial begin
    mb = new;
    mb.put(1); mb.put("abc");
    mb.get(i);
    chk("15.4.9.typeless-int", i == 1);
    chk("15.4.6.try_get-type-mismatch-negative", mb.try_get(i) < 0);
    chk("15.4.8.try_peek-type-mismatch-negative", mb.try_peek(i) < 0);
    chk("15.4.6.mismatch-not-removed", mb.num() == 1);
    mb.get(s);
    chk("15.4.9.typeless-string", s == "abc");
    $finish;
  end
endmodule
//// PROBE parameterized
module t;
  mailbox #(string) sm; mailbox #(int) im; string s; int i;
  initial begin
    sm = new; im = new(4);
    sm.put("hello"); sm.get(s);
    chk("15.4.9.param-string", s == "hello");
    im.put(3); chk("15.4.9.param-int", im.try_get(i) > 0 && i == 3);
    $finish;
  end
endmodule
//// PROBE handles
module t;
  mailbox mb, mbb, m2;
  initial begin
    mb = new; mbb = new(1); m2 = mb;
    chk("15.4.handle-copy", m2 == mb);
    chk("15.4.handle-ne", m2 != mbb);
    $finish;
  end
endmodule
//// PROBE objects
module t;
  class C; int v; endclass
  mailbox #(C) cm; C c, d;
  initial begin
    cm = new; c = new; c.v = 9; cm.put(c); cm.get(d);
    chk("15.4.object-handle-message", d == c && d.v == 9);
    $finish;
  end
endmodule
//// PROBE struct
module t;
  typedef struct packed {logic [3:0] a; logic [3:0] b;} st_t;
  mailbox #(st_t) stm; st_t x, y;
  initial begin
    stm = new(1); x.a = 1; x.b = 2;
    stm.put(x); stm.get(y);
    chk("15.4.struct-message", y == x);
    $finish;
  end
endmodule
//// PROBE exchange_processes
module t;
  mailbox #(int) m; int sum = 0;
  initial begin
    m = new(1);
    fork
      begin for (int i = 1; i <= 5; i++) m.put(i); end
      begin for (int i = 1; i <= 5; i++) begin int x; m.get(x); sum += x; end end
    join
    chk("15.4.producer-consumer-bounded", sum == 15);
    $finish;
  end
endmodule
//// PROBE new_bounds
module t;
  mailbox m0, m1, m3; int ok0 = 0, ok1 = 0, ok3 = 0;
  initial begin
    m0 = new(); m1 = new(0); m3 = new(3);
    for (int i = 0; i < 10; i++) begin
      ok0 += m0.try_put(i); ok1 += m1.try_put(i); ok3 += m3.try_put(i);
    end
    chk("15.4.1.new-default-unbounded", ok0 == 10 && m0.num() == 10);
    chk("15.4.1.new-zero-unbounded", ok1 == 10 && m1.num() == 10);
    chk("15.4.1.new-bound-n", ok3 == 3 && m3.num() == 3);
    $finish;
  end
endmodule
