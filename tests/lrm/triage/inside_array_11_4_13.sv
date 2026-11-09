// LRM 11.4.13: the set of an inside operator may be an unpacked array; the operator traverses its elements.
module t;
  int q[$] = '{3, 5, 9};
  int d[];
  initial begin
    d = new[2]; d[0] = 4; d[1] = 8;
    if (5 inside {q} && !(6 inside {q})) $display("PASS 11.4.13-inside-queue"); else $display("FAIL 11.4.13-inside-queue");
    if (8 inside {d} && !(5 inside {d})) $display("PASS 11.4.13-inside-dyn"); else $display("FAIL 11.4.13-inside-dyn");
    $finish;
  end
endmodule
