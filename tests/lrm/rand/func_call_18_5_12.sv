// LRM 18.5.12: random variables used as function arguments are solved before the call; the
// value of the call then takes part in the remaining constraints.
module t;
  class C;
    rand bit [7:0] mask, value;
    rand int unsigned b1, b2;
    function bit [7:0] lo(bit [7:0] m); return m & 8'hF0; endfunction
    function bit [7:0] hi(bit [7:0] m); return m | 8'h0F; endfunction
    function int dbl(int d); return d * 2; endfunction
    constraint c {
      mask inside {[8'h10 : 8'hF0]};
      value >= lo(mask);
      value <= hi(mask);
      b1 inside {[1:9]};
      b2 == dbl(b1) + 1;
    }
  endclass
  C o = new;
  initial begin
    int bad = 0, okc = 0;
    repeat (50) begin
      if (!o.randomize()) bad++;
      else if (o.mask < 8'h10 || o.mask > 8'hF0 || o.value < (o.mask & 8'hF0) || o.value > (o.mask | 8'h0F)
               || o.b1 < 1 || o.b1 > 9 || o.b2 != o.b1 * 2 + 1) bad++;
      else okc++;
    end
    if (bad == 0 && okc == 50) $display("PASS 18.5.12-call-with-random-args"); else $display("FAIL 18.5.12-call-with-random-args bad=%0d", bad);
    $finish;
  end
endmodule
