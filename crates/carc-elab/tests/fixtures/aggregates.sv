// Unpacked structs and unions, dynamic arrays, queues, associative arrays, foreach, assignment
// patterns and the container methods.
module t;
  typedef struct { int a; bit [7:0] b; } pair_t;
  typedef struct { pair_t p; int arr[3]; } outer_t;
  typedef union { int i; real r; } u_t;

  pair_t s, s2;
  outer_t o;
  int da[];
  int q[$];
  int aa[string];
  int ia[int];
  int fixed[4];
  int total, pf, pb;

  function automatic pair_t make(int x);
    pair_t r;
    r.a = x;
    r.b = x[7:0] + 8'd1;
    return r;
  endfunction

  initial begin
    s.a = 5;
    s.b = 8'hA5;
    s2 = s;
    s2.a = 6;
    $display("%0d %h %0d %h", s.a, s.b, s2.a, s2.b);
    s = '{a: 7, b: 8'h1};
    $display("%0d %h", s.a, s.b);
    s2 = '{default: 3};
    $display("%0d %0d", s2.a, s2.b);
    o.p = make(9);
    o.arr = '{1, 2, 3};
    $display("%0d %0d %0d %0d %0d", o.p.a, o.p.b, o.arr[0], o.arr[1], o.arr[2]);
    fixed = '{10, 20, 30, 40};
    total = 0;
    foreach (fixed[i]) total += fixed[i] * (i + 1);
    $display("total %0d", total);

    da = new[3];
    da[0] = 4; da[1] = 5; da[2] = 6;
    $display("da %0d %0d", da.size(), da[1]);
    da = new[5](da);
    $display("da %0d %0d", da.size(), da[2]);
    da.delete();
    $display("da %0d", da.size());

    q.push_back(1);
    q.push_back(2);
    q.push_front(0);
    $display("q %0d %0d %0d", q.size(), q[0], q[2]);
    pf = q.pop_front();
    pb = q.pop_back();
    $display("pop %0d %0d", pf, pb);
    q = {5, 6, 7};
    q.insert(1, 9);
    foreach (q[i]) $display("q[%0d]=%0d", i, q[i]);

    aa["x"] = 1;
    aa["y"] = 2;
    ia[3] = 30;
    ia[1] = 10;
    $display("aa %0d %0d %0d", aa.num(), aa["y"], aa.exists("z"));
    foreach (ia[k]) $display("ia[%0d]=%0d", k, ia[k]);
    begin
      string k;
      if (aa.first(k)) $display("first %s", k);
      if (aa.next(k)) $display("next %s", k);
    end
    aa.delete("x");
    $display("aa %0d", aa.size());
    $finish;
  end
endmodule
