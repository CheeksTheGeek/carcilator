// LRM 12.4.2.2: a unique if inside a function is reported per calling process; b1 glitches
// (flushed when it re-runs), b2 keeps the overlap (reported once)
module top;
  logic ca = 0, cb = 0, ea = 0, eb = 0;
  int r1 = 0, r2 = 0;
  function automatic int f1(bit a, bit b);
    unique if (a) f1 = 1;
    else if (b) f1 = 2;
    else f1 = 3;
  endfunction
  always_comb r1 = f1(ca, cb);
  always_comb r2 = f1(ea, eb);
  initial begin
    #5 ca = 1; cb = 1; ea = 1; eb = 1;     // both processes see an overlap ...
    #0 cb = 0;                             // ... b1 re-runs with no overlap: its report is flushed
    #5 $display("r1=%0d r2=%0d", r1, r2);
    $finish;
  end
endmodule
