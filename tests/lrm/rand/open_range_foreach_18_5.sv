// LRM 18.5: open-ended inside ranges, foreach with index arithmetic, a null rand handle in a guard.
class K; int nr; rand int a[4]; rand bit [7:0] v; rand bit [7:0] u;
 constraint c { foreach (a[i]) a[i] == i*10; v inside {[200:$]}; }
endclass
class N; rand K k; rand bit g; rand int z; constraint c { if (g) k.v == 5; } endclass
module t; K o = new; N n = new; int ok, bad = 0;
 initial begin
  repeat (20) begin ok = o.randomize(); if (!ok || o.a[2] != 20 || o.a[3] != 30 || o.v < 200) bad++; end
  if (bad == 0) $display("PASS 18.5-open-range-foreach"); else $display("FAIL 18.5-open-range-foreach %0d", bad);
  n.k = null; ok = n.randomize(); ;
 end
endmodule
