// LRM 6.8: a four-state variable that is never written starts as X; a net with no driver as Z;
// a two-state variable as 0. A function that never assigns its return value returns X.
module t;
  typedef struct packed { logic [1:0] f; logic [1:0] g; } ps_t;
  typedef struct { logic [1:0] f; int g; } us_t;
  logic a; integer i; reg [3:0] r; bit b; int j; wire w; wire [1:0] w2; tri1 t1;
  logic [3:0] arr [2];
  ps_t ps; us_t us;
  logic [3:0] q [$];
  function automatic logic [3:0] noret(input int dummy);
    logic [3:0] unused;
    if (dummy == 12345) noret = 4'd1;
  endfunction
  function automatic logic loc(input int dummy);
    logic l;
    return l;
  endfunction
  initial begin
    static logic sl;
    automatic logic al;
    logic dl;
    $display("a=%b i=%b r=%b b=%b j=%0d w=%b w2=%b t1=%b arr0=%b", a, i, r, b, j, w, w2, t1, arr[0]);
    $display("ps=%b us.f=%b us.g=%0d", ps, us.f, us.g);
    $display("sl=%b al=%b dl=%b", sl, al, dl);
    $display("noret=%b loc=%b", noret(0), loc(0));
    begin : blk
      logic bl;
      static logic bs;
      $display("blk bl=%b bs=%b", bl, bs);
    end
    $finish;
  end
endmodule
