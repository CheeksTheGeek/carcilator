// LRM 18.5 / 11.4.9: reduction operators in constraints, on operands up to 64 bits wide.
module t;
  class C64; rand bit [63:0] v; rand bit a, x, o;
    constraint c { a == &v; x == ^v; o == |v; } endclass
  class C100; rand bit [99:0] v; rand bit o, n;
    constraint c { o == |v; n == ~&v; } endclass
  C64 c64 = new; C100 c100 = new;
  initial begin
    int bad = 0;
    repeat (40) begin
      if (!c64.randomize() || c64.a !== (&c64.v) || c64.x !== (^c64.v) || c64.o !== (|c64.v)) bad++;
      if (!c100.randomize() || c100.o !== (|c100.v) || c100.n !== ~(&c100.v)) bad++;
    end
    if (bad == 0) $display("PASS 18.5-reduction-wide"); else $display("FAIL 18.5-reduction-wide bad=%0d", bad);
    $finish;
  end
endmodule
