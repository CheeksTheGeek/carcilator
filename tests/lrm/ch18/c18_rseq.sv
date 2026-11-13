// LRM 18.17.1 / 18.17.6 / 18.17.7: recursive productions, production arguments, break
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE rseq_recurse_break
module t;
  // 18.17.6: break ends the whole randsequence even from inside a recursive production
  int o, i;
  initial begin
    o = 0; i = 0;
    randsequence (main)
      main : add add recurse recurse;
      recurse : { i++; if (i >= 3) break; } add recurse;
      add : { o++; };
    endsequence
    chk("18.17.1.recursive-production-break", o == 4 && i == 3);
    $finish;
  end
endmodule
//// PROBE rseq_recurse_if
module t;
  // the grammar's own choice ends the recursion
  int cnt;
  initial begin
    cnt = 0;
    randsequence (main)
      main : rec;
      rec : { cnt++; } if (cnt < 5) rec;
    endsequence
    chk("18.17.1.recursion-ends-by-if-production", cnt == 5);
    $finish;
  end
endmodule
//// PROBE rseq_mutual
module t;
  int la, lb;
  initial begin
    la = 0; lb = 0;
    randsequence (a)
      a : { la++; } if (la < 3) b;
      b : { lb++; } if (lb < 3) a;
    endsequence
    chk("18.17.1.mutual-recursion", la == 3 && lb == 2);
    $finish;
  end
endmodule
//// PROBE rseq_recurse_weighted
module t;
  int n, runs, ok;
  initial begin
    ok = 1;
    for (runs = 0; runs < 50; runs++) begin
      n = 0;
      randsequence (main)
        main : list;
        list : item list := 3 | item := 1;
        item : { n++; };
      endsequence
      if (n < 1) ok = 0;
    end
    chk("18.17.1.recursive-weighted-list-terminates", ok);
    $finish;
  end
endmodule
//// PROBE rseq_recurse_args
module t;
  int pre[$], post[$];
  initial begin
    // 18.17.6: each activation has its own argument: it is restored when the recursive call returns
    randsequence (main)
      main : rec(3);
      rec (int n) : { pre.push_back(n); } if (n > 1) rec(n - 1) { post.push_back(n); };
    endsequence
    chk("18.17.6.recursive-production-arguments-pre", pre.size() == 3 && pre[0] == 3 && pre[1] == 2 && pre[2] == 1);
    chk("18.17.6.recursive-production-arguments-restored", post.size() == 3 && post[0] == 1 && post[1] == 2 && post[2] == 3);
    $finish;
  end
endmodule
//// PROBE rseq_recurse_values
module t;
  int n = 0;
  int seen[$];
  initial begin
    // 18.17.7: the variable that holds a production value (`item`) is per activation of a recursive rule:
    // after the inner activations return, `item` is still this activation value
    randsequence (main)
      main : lst;
      lst : item more { seen.push_back(item); };
      more : if (n < 4) lst;
      int item : { n++; return n; };
    endsequence
    chk("18.17.7.recursive-production-values-per-activation", seen.size() == 4 && seen[0] == 4 && seen[1] == 3 && seen[2] == 2 && seen[3] == 1);
    $finish;
  end
endmodule
