// LRM 18.4: a rand unpacked struct is solved with its random members (those declared rand/randc);
// a packed struct is one integral variable and its members may be constrained.
module t;
  typedef enum bit [1:0] {EA = 0, EB = 1, EC = 3} e_t;
  typedef struct { rand bit [3:0] id; rand bit [2:0] size; int fixed; rand e_t e; } mixed_t;
  typedef struct { rand bit [3:0] a; rand bit [3:0] b; } in_t;
  typedef struct { rand in_t inr; rand bit [3:0] x; } out_t;
  typedef struct { bit [3:0] p; bit [3:0] q; } plain_t;
  typedef struct packed { bit [7:0] hi; int lo; } pk_t;
  class C;
    rand mixed_t m;
    rand out_t o;
    rand plain_t pl;                   // no member declares rand: all are random (see spike)
    rand pk_t pk;
    constraint c {
      m.size == 5; o.inr.a > 10; o.x < 3; pl.p == 7;
      pk.hi inside {8'hA0, 8'hB0}; pk.lo inside {[-5 : 100]};
    }
  endclass
  C obj = new;
  initial begin
    int bad = 0; bit seen_id = 0, seen_b = 0, seen_q = 0, seen_neg = 0, seen_e = 0;
    obj.m.fixed = 42;
    repeat (200) begin
      if (!obj.randomize()) bad++;
      else begin
        if (obj.m.size != 5 || obj.m.fixed != 42 || !(obj.m.e inside {EA, EB, EC})) bad++;
        if (obj.o.inr.a <= 10 || obj.o.x >= 3 || obj.pl.p != 7) bad++;
        if (!(obj.pk.hi inside {8'hA0, 8'hB0}) || obj.pk.lo < -5 || obj.pk.lo > 100) bad++;
        if (obj.m.id != 0) seen_id = 1;
        if (obj.o.inr.b != 0) seen_b = 1;
        if (obj.pl.q != 0) seen_q = 1;
        if (obj.pk.lo < 0) seen_neg = 1;
        if (obj.m.e == EC) seen_e = 1;
      end
    end
    if (bad == 0 && seen_id && seen_b && seen_q && seen_neg && seen_e) $display("PASS 18.4-struct");
    else $display("FAIL 18.4-struct bad=%0d %b%b%b%b%b", bad, seen_id, seen_b, seen_q, seen_neg, seen_e);
    $finish;
  end
endmodule
