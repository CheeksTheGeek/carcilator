// Multi-dimensional foreach with break/continue, descending ranges, queue concatenation,
// array reduction/ordering methods, aggregate ?: and function returning arrays.
module t;
  typedef struct { int x; int y; } pt_t;
  int m[2][3];
  int d[3:0];
  int q[$];
  int r[$];
  int e[$];
  pt_t pts[2];
  pt_t pa, pb, pc;
  bit sel;
  int n;

  function automatic pt_t mk(int a, int b);
    pt_t p;
    p.x = a;
    p.y = b;
    return p;
  endfunction

  initial begin
    foreach (m[i, j]) m[i][j] = i * 10 + j;
    foreach (m[i, j]) begin
      if (j == 1) continue;
      if (i == 1 && j == 2) break;
      $display("m[%0d][%0d]=%0d", i, j, m[i][j]);
    end
    d = '{4, 3, 2, 1};
    foreach (d[i]) $display("d[%0d]=%0d", i, d[i]);
    q = {1, 2, 3};
    r = {q, 4, 5};
    $display("r %0d %0d %0d", r.size(), r[0], r[4]);
    r = {r, r};
    $display("r %0d", r.size());
    r = {};
    $display("r %0d", r.size());
    q = {9, 3, 7, 1};
    q.sort();
    $display("sorted %0d %0d %0d %0d", q[0], q[1], q[2], q[3]);
    q.reverse();
    $display("rev %0d %0d %0d %0d", q[0], q[1], q[2], q[3]);
    q.rsort();
    $display("rsort %0d %0d", q[0], q[3]);
    n = q.sum();
    $display("sum %0d", n);
    n = q.product();
    $display("product %0d", n);
    r = q.max();
    $display("max %0d", r[0]);
    r = q.min();
    $display("min %0d", r[0]);
    pa = mk(1, 2);
    pb = mk(3, 4);
    sel = 1;
    pc = sel ? pa : pb;
    $display("pc %0d %0d", pc.x, pc.y);
    sel = 0;
    pc = sel ? pa : pb;
    $display("pc %0d %0d", pc.x, pc.y);
    pts = '{mk(5, 6), mk(7, 8)};
    $display("pts %0d %0d %0d", pts[0].x, pts[0].y, pts[1].y);
    pts[1] = pa;
    $display("pts %0d", pts[1].x);
    $display("mk %0d", mk(11, 12).y);
    $finish;
  end
endmodule
