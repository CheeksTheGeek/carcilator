// LRM 23.6 / 23.7: hierarchical names reach variables of named procedural blocks.
module t;
  integer r;
  initial begin : outer
    integer a;
    a = 7;
    begin : inner
      integer b;
      b = 9;
    end
  end
  initial begin
    #1;
    r = t.outer.a + t.outer.inner.b;
    if (r == 16) $display("PASS 23.6-named-block-xref"); else $display("FAIL 23.6-named-block-xref r=%0d", r);
    $finish;
  end
endmodule
