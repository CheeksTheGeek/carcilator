// LRM 15.4.9: typeless mailbox carrying class handles, reals, wide and four-state vectors
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE kinds
module t;
  class C; int v; endclass
  class D; int w; endclass
  mailbox mb = new;
  C c, c2; D d; real r, r2; logic [99:0] wv, wv2; logic [3:0] x4, x42; string s;
  initial begin
    c = new; c.v = 5; r = 2.5; wv = {20{5'b10x01}}; x4 = 4'b1x0z;
    mb.put(c); mb.put(r); mb.put(wv); mb.put(x4); mb.put("txt");
    chk("15.4.9.tl-count", mb.num() == 5);
    chk("15.4.9.tl-class-mismatch", mb.try_get(d) < 0 && mb.num() == 5);
    mb.get(c2);
    chk("15.4.9.tl-class-handle", c2 == c && c2.v == 5);
    mb.get(r2);
    chk("15.4.9.tl-real", r2 == 2.5);
    mb.get(wv2);
    chk("15.4.9.tl-wide", wv2 === wv);
    mb.get(x42);
    chk("15.4.9.tl-fourstate", x42 === 4'b1x0z);
    mb.get(s);
    chk("15.4.9.tl-string-literal", s == "txt" && mb.num() == 0);
    $finish;
  end
endmodule
//// PROBE blocked
module t;
  mailbox mb = new(1); int r = 0, g = 0, v;
  initial begin
    mb.put(1);
    fork begin mb.put(2); r = 1; end join_none
    #1 chk("15.4.9.tl-bound-blocks", r == 0);
    mb.get(v); #1;
    chk("15.4.9.tl-bound-release", r == 1 && v == 1 && mb.num() == 1);
    $finish;
  end
endmodule
