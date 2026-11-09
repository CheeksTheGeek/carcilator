// LRM 7.8.4 / 7.8.6: an associative array may be indexed by a class handle; different objects are different keys.
module t;
  class C; int id; endclass
  int aa[C];
  C a, b;
  initial begin
    a = new; b = new;
    aa[a] = 1; aa[b] = 2;
    if (aa.num() == 2 && aa[a] == 1 && aa[b] == 2) $display("PASS 7.8-class-handle-index"); else $display("FAIL 7.8-class-handle-index n=%0d", aa.num());
    $finish;
  end
endmodule
