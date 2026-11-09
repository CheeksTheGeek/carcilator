// LRM 23.6 / 6.21: static variables of named blocks, generate blocks and subroutines are reachable by hierarchical name,
// are initialised once, and keep their value across loop passes; shared module definitions resolve upward names per instance.
module leaf;
  integer id;
  initial id = 0;
  initial begin : probe
    static int hits = 5;
    hits = hits + 1;
  end
endmodule

module t;
  integer r;
  initial begin : first
    static int x = 0;
    while (x < 4) begin : outer_loop
      static int y = 0;
      y = y + 1;
      x = x + 1;
    end
  end
  function automatic int bump();
    static int calls = 10;
    calls = calls + 1;
    return calls;
  endfunction
  for (genvar g = 0; g < 2; g++) begin : gen
    leaf u ();
    integer tag = g + 100;
    initial begin : gblk
      static int s = g * 10;
      s = s + 1;
    end
  end
  initial begin
    #1;
    if (first.outer_loop.y == 4) $display("PASS 6.21-static-init-once-in-loop"); else $display("FAIL 6.21-static-init-once-in-loop y=%0d", first.outer_loop.y);
    void'(bump()); void'(bump());
    if (bump.calls == 12) $display("PASS 23.6-subroutine-static"); else $display("FAIL 23.6-subroutine-static calls=%0d", bump.calls);
    if (gen[0].gblk.s == 1 && gen[1].gblk.s == 11) $display("PASS 23.6-generate-block-static"); else $display("FAIL 23.6-generate-block-static %0d %0d", gen[0].gblk.s, gen[1].gblk.s);
    if (gen[0].u.probe.hits == 6 && gen[1].u.probe.hits == 6) $display("PASS 23.6-per-instance-block-static"); else $display("FAIL 23.6-per-instance-block-static");
    gen[1].u.probe.hits = 40;
    if (gen[1].u.probe.hits == 40 && gen[0].u.probe.hits == 6) $display("PASS 23.6-write-through-name"); else $display("FAIL 23.6-write-through-name");
    $finish;
  end
endmodule
