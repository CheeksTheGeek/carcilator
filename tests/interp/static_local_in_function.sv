// Static locals of functions keep their value between calls and take their initialiser once;
// slang's constant folding of the call must not hide that.
function integer unit_f;
  static integer i = 0;
  return ++i;
endfunction

package p;
  function integer pf;
    static integer n = 100;
    n += 10;
    return n;
  endfunction
endpackage

module t;
  function integer f;
    static integer i = 0;
    return ++i;
  endfunction
  function integer g;
    integer j = 10;
    j++;
    return j;
  endfunction
  function integer h;
    static integer i;
    i = i + 1;
    return i;
  endfunction
  function automatic integer a;
    static integer cnt = 7;
    integer fresh = 3;
    fresh++;
    cnt++;
    return cnt * 10 + fresh;
  endfunction
  initial begin
    $display("%0d %0d", f(), f());
    $display("%0d %0d", g(), g());
    $display("%0d %0d", h(), h());
    $display("%0d %0d", a(), a());
    $display("%0d %0d", unit_f(), unit_f());
    $display("%0d %0d", p::pf(), p::pf());
    $finish;
  end
endmodule
