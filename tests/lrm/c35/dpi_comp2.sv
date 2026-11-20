`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  typedef struct { byte c; int i; real d; longint l; shortint s; } mix_t;
  typedef struct { int a[3]; mix_t m; } nest_t;
  typedef struct { logic [39:0] w; bit [7:0] bv; logic one; } vec_t;
  import "DPI-C" function int c_mix(input mix_t s);
  import "DPI-C" function void c_mix_inout(inout mix_t s);
  import "DPI-C" function int c_nest(input nest_t s);
  import "DPI-C" function void c_nest_out(output nest_t s);
  import "DPI-C" function int c_desc(input int a [2:0]);
  import "DPI-C" function void c_desc_out(output int a [2:0]);
  import "DPI-C" function int c_2d(input int a [2][3]);
  import "DPI-C" function int c_arrstruct(input mix_t a [2]);
  import "DPI-C" function int c_vec(input vec_t v);
  import "DPI-C" function void c_vec_out(output vec_t v);
  mix_t m = '{c: -2, i: 1000, d: 2.5, l: 64'sd5000000000, s: -7};
  nest_t n = '{a: '{1, 2, 3}, m: '{c: 4, i: 5, d: 0.5, l: 6, s: 7}};
  nest_t no;
  int d3[2:0] = '{30, 20, 10};
  int dout[2:0];
  int g[2][3] = '{'{1, 2, 3}, '{10, 20, 30}};
  mix_t as[2] = '{'{c: 1, i: 2, d: 3.0, l: 4, s: 5}, '{c: 10, i: 20, d: 30.0, l: 40, s: 50}};
  vec_t v = '{w: 40'h12_3456_789a, bv: 8'hc3, one: 1'b1};
  vec_t vo;
  initial begin
    `CHK("35.5.struct-mixed-padding", c_mix(m) == 1)
    c_mix_inout(m);
    `CHK("35.5.struct-inout", m.c == -3 && m.i == 1001 && m.d == 3.5 && m.l == 64'sd5000000001 && m.s == -8)
    `CHK("35.5.struct-with-array-member", c_nest(n) == 1)
    c_nest_out(no);
    `CHK("35.5.struct-nested-output", no.a[0] == 100 && no.a[2] == 300 && no.m.i == 55 && no.m.d == 1.25)
    `CHK("35.5.array-descending-range-c-index-0-is-lowest", c_desc(d3) == 1)
    c_desc_out(dout);
    `CHK("35.5.array-descending-output", dout[0] == 7 && dout[1] == 8 && dout[2] == 9)
    `CHK("35.5.array-2d-row-major", c_2d(g) == 1)
    `CHK("35.5.array-of-struct", c_arrstruct(as) == 1)
    `CHK("35.5.struct-packed-members", c_vec(v) == 1)
    c_vec_out(vo);
    `CHK("35.5.struct-packed-members-output", vo.w === 40'h0a_bcde_f012 && vo.bv == 8'h5a && vo.one === 1'bz)
    $finish;
  end
endmodule
