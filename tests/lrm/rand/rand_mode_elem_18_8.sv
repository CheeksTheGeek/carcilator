// LRM 18.8: for unpacked array variables rand_mode can name individual elements (the index
// selects one; omitting it affects all); for unpacked structure variables it can name members.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
typedef struct {
  rand bit [3:0] x;
  rand bit [3:0] y;
} S;
class C;
  rand bit [3:0] a[4];
  rand S s;
  rand bit [3:0] z;
endclass
module t;
  C o = new;
  bit [3:0] f0, f1, f2, f3, fx, fy;
  bit v0, v1, v2, v3, vx, vy, vz;
  int r;
  task automatic sample(input int n);
    {v0, v1, v2, v3, vx, vy, vz} = '0;
    void'(o.randomize());
    {f0, f1, f2, f3, fx, fy} = {o.a[0], o.a[1], o.a[2], o.a[3], o.s.x, o.s.y};
    repeat (n) begin
      void'(o.randomize());
      v0 |= o.a[0] != f0; v1 |= o.a[1] != f1; v2 |= o.a[2] != f2; v3 |= o.a[3] != f3;
      vx |= o.s.x != fx; vy |= o.s.y != fy;
    end
  endtask
  initial begin
    o.a[1].rand_mode(0);
    sample(60);
    chk("18.8.element-off-only-that-element", !v1 && v0 && v2 && v3);
    chk("18.8.element-rand_mode-read", o.a[1].rand_mode() == 0 && o.a[0].rand_mode() == 1);
    o.a.rand_mode(0);
    o.a[2].rand_mode(1);
    sample(60);
    chk("18.8.whole-array-off-then-element-on", !v0 && !v1 && v2 && !v3);
    o.a.rand_mode(1);
    sample(60);
    chk("18.8.whole-array-on-resets-elements", v0 && v1 && v2 && v3);
    for (int i = 0; i < 4; i++) if (i != 3) o.a[i].rand_mode(0);
    sample(60);
    chk("18.8.element-index-expression", !v0 && !v1 && !v2 && v3);
    o.a.rand_mode(1);
    o.s.x.rand_mode(0);
    sample(60);
    chk("18.8.struct-member-off", !vx && vy && v0);
    o.s.rand_mode(0);
    o.s.y.rand_mode(1);
    sample(60);
    chk("18.8.struct-whole-off-member-on", !vx && vy);
    o.s.rand_mode(1);
    sample(60);
    chk("18.8.struct-whole-on", vx && vy);
    $finish;
  end
endmodule
