// A static function that keeps a local between calls (LRM 13.3.1), called from an event-driven
// thread: it names no module variable but is not state-free, so it must not become one of the
// typed functions of event-driven callers (module `pf`).
module pure_fn_kept_local;
  function int count_calls(input int step);
    int c;
    c = c + step;
    return c;
  endfunction
  function automatic logic [199:0] widen(input logic [199:0] x);
    return {x[198:0], x[199]};
  endfunction
  logic [199:0] w;
  initial begin
    w = 200'h1;
    repeat (3) begin
      #1;
      w = widen(w);
      $display("t=%0t n=%0d w=%h", $time, count_calls(2), w);
    end
    #1 $display("t=89 done");
    $finish;
  end
endmodule
