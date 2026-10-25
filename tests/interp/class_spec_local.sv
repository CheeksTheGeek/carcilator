// A class specialization (Bar#(Baz)) named only by locals, arguments and return types of
// subroutines and blocks must still become a class (t_cuse_forward).
class Baz;
  int v = 7;
endclass

class Bar #(
    type T
) extends T;
  int w = 3;
endclass

class Foo;
  typedef struct {int field;} Zee;
  function int t1();
    Bar #(Baz) b = new;
    return b.v + b.w;
  endfunction
  function int t2(Bar#(Baz)::T b);
    return b.v;
  endfunction
  function Bar#(Baz) mk();
    Bar#(Baz) r = new;
    r.w = 11;
    return r;
  endfunction
endclass

module t;
  initial begin
    Foo f;
    Bar#(Baz) loc;
    Baz z;
    f = new;
    z = new;
    $display("t1=%0d t2=%0d", f.t1(), f.t2(z));
    loc = f.mk();
    $display("mk=%0d", loc.v + loc.w);
    begin : blk
      Bar#(Baz) inner = new;
      $display("inner=%0d", inner.w);
    end
    $write("*-* All Finished *-*\n");
    $finish;
  end
endmodule
