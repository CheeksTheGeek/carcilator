// A class specialization named only inside a method body (a static call, a local) is declared.
class Reg #(type T = int, string N = "x");
  static function string who(); return N; endfunction
  static function int twice(int v); return 2 * v; endfunction
endclass
class It #(type T = int);
  T v;
  function new(T x); v = x; endfunction
  function T first(); return v; endfunction
endclass
class User;
  typedef Reg#(User, "u") rt;
  function string name(); return rt::who(); endfunction
  function int d(int v); return Reg#(int, "i")::twice(v); endfunction
  extern function int viaExtern();
  function int viaLocal();
    begin
      It#(int) iter = new(41);
      return iter.first() + 1;
    end
  endfunction
endclass
function int User::viaExtern();
  begin
    It#(longint) it2 = new(7);
    if (1) begin
      It#(shortint) it3;     // only named, never called
      it3 = null;
      return int'(it2.first()) + Reg#(real, "r")::twice(1) + (it3 == null ? 0 : 5);
    end
  end
endfunction
module t;
  User u = new;
  initial begin
    if (u.name() != "u") begin $display("FAIL name %s", u.name()); $stop; end
    if (u.d(4) != 8) begin $display("FAIL d"); $stop; end
    if (u.viaLocal() != 42) begin $display("FAIL local"); $stop; end
    if (u.viaExtern() != 9) begin $display("FAIL extern"); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
