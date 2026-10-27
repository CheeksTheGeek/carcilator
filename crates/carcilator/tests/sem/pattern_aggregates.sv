// %p of unpacked aggregates prints the elements, like the reference.
module t;
  int a[];
  int q[$];
  int u[3] = '{1, 2, 3};
  typedef struct {int x; byte y;} s_t;
  s_t s = '{5, 6};
  string str[] = {"hi", "yo"};
  int aa[string];
  string got;
  initial begin
    got = $sformatf("%p", a);
    if (got != "'{}") $stop;
    a = new[2]; a[0] = 10; a[1] = 11;
    got = $sformatf("%p %p", a, u);
    if (got != "'{'ha, 'hb} '{'h1, 'h2, 'h3}") $stop;
    q.push_back(7);
    got = $sformatf("%p %p %p", q, s, str);
    if (got != "'{'h7} '{x:'h5, y:'h6} '{\"hi\", \"yo\"}") $stop;
    aa["k"] = 3;
    got = $sformatf("%p", aa);
    if (got != "'{\"k\":'h3}") $stop;
    $display("PASS");
    $finish;
  end
endmodule
