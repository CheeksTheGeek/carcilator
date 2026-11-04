// Random stability (IEEE 1800-2023 18.14): objects with the same seed draw the same values,
// set_randstate restores the stream, the object's stream does not depend on other draws.
class P;
  rand bit [31:0] x;
  rand bit [15:0] y;
  constraint c { y > 100; }
endclass

module t;
  P p, q;
  bit [31:0] x1, x2;
  string st;
  initial begin
    p = new; q = new;
    p.srandom(42); q.srandom(42);
    void'(p.randomize()); void'(q.randomize());
    if (p.x != q.x || p.y != q.y) $display("FAIL same seed %0d %0d", p.x, q.x);
    void'($urandom());                  // the thread RNG does not move an object's stream
    void'(p.randomize()); void'(q.randomize());
    if (p.x != q.x || p.y != q.y) $display("FAIL after a thread draw");
    st = p.get_randstate();
    void'(p.randomize()); x1 = p.x;
    p.set_randstate(st);
    void'(p.randomize()); x2 = p.x;
    if (x1 != x2) $display("FAIL randstate %0d %0d", x1, x2);
    q.srandom(7);
    void'(q.randomize());
    if (q.x == p.x && q.y == p.y) $display("FAIL different seeds agree");
    $display("PASS");
    $finish;
  end
endmodule
