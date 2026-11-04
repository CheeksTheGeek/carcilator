// sort/rsort ... with (key) order the elements by the key expression (LRM 7.12.2), stably;
// dynamic arrays, queues and fixed arrays; integral, string and signed keys.
class P;
  string n;
  int w;
  function new(string n, int w); this.n = n; this.w = w; endfunction
endclass
module t;
  int q[$];
  int da[];
  int fa[4];
  string names[$];
  P ps[$];
  byte sb[$];
  string s;
  function automatic void mk(string n, int w); P p = new(n, w); ps.push_back(p); endfunction
  function automatic string qs(int a[$]); string r = ""; foreach (a[i]) r = {r, $sformatf("%0d,", a[i])}; return r; endfunction
  function automatic string das(int a[]); string r = ""; foreach (a[i]) r = {r, $sformatf("%0d,", a[i])}; return r; endfunction
  function automatic string fas(int a[4]); string r = ""; foreach (a[i]) r = {r, $sformatf("%0d,", a[i])}; return r; endfunction
  function automatic string sbs(byte a[$]); string r = ""; foreach (a[i]) r = {r, $sformatf("%0d,", a[i])}; return r; endfunction
  function automatic string ns(string a[$]); string r = ""; foreach (a[i]) r = {r, a[i], ","}; return r; endfunction
  initial begin
    q = '{5, 3, 9, 1, 7}; fa = '{4, 1, 3, 2}; sb = '{3, -2, 1, -5};
    names = '{"pear", "fig", "banana", "kiwi"};
    // by a function of the element
    q.sort with (-item);
    if (qs(q) != "9,7,5,3,1,") begin $display("FAIL neg %s", qs(q)); $stop; end
    q.rsort with (item % 4);
    // keys 1,3,1,3,1 -> descending: 7(3) 3(3) then 9,5,1 (1) in their previous (stable) order
    if (qs(q) != "7,3,9,5,1,") begin $display("FAIL rsort %s", qs(q)); $stop; end
    da = new[4]('{8, 6, 7, 5});
    da.sort with (item);
    if (das(da) != "5,6,7,8,") begin $display("FAIL dyn %s", das(da)); $stop; end
    fa.sort with (item * item);
    if (fas(fa) != "1,2,3,4,") begin $display("FAIL fixed %s", fas(fa)); $stop; end
    // a string-valued ordering by length
    names.sort with (item.len());
    if (ns(names) != "fig,pear,kiwi,banana,") begin $display("FAIL strkey %s", ns(names)); $stop; end
    // class handles by a property
    mk("a", 3); mk("b", 1); mk("c", 2);
    ps.sort with (item.w);
    s = {ps[0].n, ps[1].n, ps[2].n};
    if (s != "bca") begin $display("FAIL objs %s", s); $stop; end
    ps.rsort with (item.w);
    s = {ps[0].n, ps[1].n, ps[2].n};
    if (s != "acb") begin $display("FAIL robjs %s", s); $stop; end
    // signed keys order by value
    sb.sort with (item);
    if (sbs(sb) != "-5,-2,1,3,") begin $display("FAIL signed %s", sbs(sb)); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
