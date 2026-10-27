// A static local of a class method is shared by every object and initialised once.
class C;
  function int f(); static int st = 2; st++; return st; endfunction
  function int g(); int au = 2; au++; return au; endfunction
endclass
module t;
  C a = new, b = new;
  int v;
  initial begin
    v = a.f(); if (v !== 3) $stop;
    v = a.f(); if (v !== 4) $stop;
    v = b.f(); if (v !== 5) $stop;
    v = b.g(); if (v !== 3) $stop;
    v = a.g(); if (v !== 3) $stop;
    $display("PASS");
    $finish;
  end
endmodule
