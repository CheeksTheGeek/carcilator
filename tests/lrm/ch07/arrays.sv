`include "chk.svh"
//@rule 7.4.1-packed-array
module r_7_4_1_packed_array;
  logic [3:0][7:0] a; bit [2:0][1:0] b;
  initial begin
    a = 32'hAABBCCDD; b = 6'b10_01_11;
    `CHK("7.4.1-packed-array", a[3] == 8'hAA && a[0] == 8'hDD && a[1][3:0] == 4'hC && b[2] == 2 && b[0] == 3 && $bits(a) == 32 && a[2][7] == 1)
  end
endmodule
//@rule 7.4.1-packed-array-write
module r_7_4_1_packed_array_write;
  logic [1:0][3:0] a;
  initial begin a = '0; a[1] = 4'hF; a[0][2] = 1; `CHK("7.4.1-packed-array-write", a == 8'hF4) end
endmodule
//@rule 7.4.1-packed-multi
module r_7_4_1_packed_multi;
  logic [1:0][2:0][3:0] m;
  initial begin m = 24'h123_456; m[1][2] = 4'h7; `CHK("7.4.1-packed-multi", m[0][0] == 4'h6 && m[1][2] == 7 && $bits(m) == 24 && m[0] == 12'h456) end
endmodule
//@rule 7.4.1-packed-slice
module r_7_4_1_packed_slice;
  logic [7:0][3:0] a; logic [7:0] b;
  initial begin
    a = 32'h1234_5678; b = a[3:2]; 
    `CHK("7.4.1-packed-slice", b == 8'h56 && a[7:6] == 8'h12 && a[0 +: 2] == 8'h78 && a[7 -: 2] == 8'h12)
  end
endmodule
//@rule 7.4.1-packed-dirs
module r_7_4_1_packed_dirs;
  logic [0:3][7:0] a;
  initial begin a = 32'h11223344; `CHK("7.4.1-packed-dirs", a[0] == 8'h11 && a[3] == 8'h44) end
endmodule
//@rule 7.4.1-packed-dim-size
module r_7_4_1_packed_dim_size;
  logic [7:0] a; logic b [7]; 
  initial `CHK("7.4.1-packed-dim-size", $bits(a) == 8 && $size(a) == 8 && $size(b) == 7 && $bits(b) == 7)
endmodule
//@rule 7.4.2-unpacked-array
module r_7_4_2_unpacked_array;
  int a [8]; int b [0:7]; int c [7:0]; int d [2][3];
  initial begin
    a[0] = 1; b[7] = 2; c[0] = 3; d[1][2] = 4;
    `CHK("7.4.2-unpacked-array", a[0] == 1 && b[7] == 2 && c[0] == 3 && d[1][2] == 4 && $size(a) == 8 && $size(d, 2) == 3)
  end
endmodule
//@rule 7.4.2-unpacked-sizes
module r_7_4_2_unpacked_sizes;
  int a [5]; int b [2:6]; int c [6:2];
  initial `CHK("7.4.2-unpacked-sizes", $size(a) == 5 && $size(b) == 5 && $size(c) == 5 && $left(b) == 2 && $right(b) == 6 && $left(c) == 6 && $right(c) == 2)
endmodule
//@rule 7.4.2-unpacked-init
module r_7_4_2_unpacked_init;
  int a [4]; logic [3:0] b [2]; bit c[3];
  initial `CHK("7.4.2-unpacked-init", a[0] == 0 && a[3] == 0 && b[0] === 4'bx && c[2] == 0)
endmodule
//@rule 7.4.2-unpacked-oob-read
module r_7_4_2_unpacked_oob_read;
  int a [4]; logic [3:0] b [4]; int i = 9; int r; logic [3:0] rb;
  initial begin a = '{1, 2, 3, 4}; r = a[i]; rb = b[i]; `CHK("7.4.2-unpacked-oob-read", r == 0 && rb === 4'bx) end
endmodule
//@rule 7.4.2-unpacked-oob-read-x-index
module r_7_4_2_unpacked_oob_read_x;
  int a [4]; int r; logic [3:0] i = 4'bx;
  initial begin a = '{1, 2, 3, 4}; r = a[i]; `CHK("7.4.2-unpacked-oob-read-x-index", r == 0) end
endmodule
//@rule 7.4.2-unpacked-oob-write
module r_7_4_2_unpacked_oob_write;
  int a [4]; int i = 9;
  initial begin a = '{1, 2, 3, 4}; a[i] = 99; `CHK("7.4.2-unpacked-oob-write", a[0] == 1 && a[1] == 2 && a[2] == 3 && a[3] == 4) end
endmodule
//@rule 7.4.2-packed-oob-read
module r_7_4_2_packed_oob_read;
  logic [7:0] v = 8'hFF; logic r; int i = 9; logic [3:0] p;
  initial begin r = v[i]; p = v[i +: 4]; `CHK("7.4.2-packed-oob-read", r === 1'bx && p === 4'bx) end
endmodule
//@rule 7.4.2-packed-oob-partial
module r_7_4_2_packed_oob_partial;
  logic [7:0] v = 8'hFF; logic [3:0] p; int i = 6;
  initial begin p = v[i +: 4]; `CHK("7.4.2-packed-oob-partial", p === 4'bxx11) end
endmodule
//@rule 7.4.2-packed-oob-write
module r_7_4_2_packed_oob_write;
  logic [7:0] v = 8'h00; int i = 9;
  initial begin v[i] = 1; `CHK("7.4.2-packed-oob-write", v == 8'h00) end
endmodule
//@rule 7.4.3-array-ops
module r_7_4_3_array_ops;
  int a [3] = '{1, 2, 3}; int b [3] = '{1, 2, 3}; int c [3] = '{1, 2, 4}; int d [3];
  initial begin
    d = a;
    `CHK("7.4.3-array-ops", a == b && a != c && d == a && !(a == c) && (d[2] == 3))
  end
endmodule
//@rule 7.4.3-array-slice-unpacked
module r_7_4_3_array_slice_unpacked;
  int a [6] = '{0, 1, 2, 3, 4, 5}; int b [3]; int c [2];
  initial begin
    b = a[1:3]; c = a[4:5];
    `CHK("7.4.3-array-slice-unpacked", b[0] == 1 && b[2] == 3 && c[0] == 4 && c[1] == 5)
  end
endmodule
//@rule 7.4.3-array-slice-write
module r_7_4_3_array_slice_write;
  int a [5] = '{0, 0, 0, 0, 0}; int b [2] = '{7, 8};
  initial begin a[1:2] = b; `CHK("7.4.3-array-slice-write", a[0] == 0 && a[1] == 7 && a[2] == 8 && a[3] == 0) end
endmodule
//@rule 7.4.3-array-slice-dyn-position
module r_7_4_3_array_slice_dyn_position;
  int a [6] = '{0, 1, 2, 3, 4, 5}; int b [2]; int i = 2;
  initial begin b = a[i +: 2]; `CHK("7.4.3-array-slice-dyn-position", b[0] == 2 && b[1] == 3) end
endmodule
//@rule 7.4.3-array-slice-dyn-desc
module r_7_4_3_array_slice_dyn_desc;
  int a [5:0] = '{50, 40, 30, 20, 10, 0}; int b [1:0]; int c [0:1]; int i = 4;
  initial begin
    b = a[i -: 2]; c = a[1 +: 2];
    `CHK("7.4.3-array-slice-dyn-desc", b[1] == 40 && b[0] == 30 && c[0] == 20 && c[1] == 10)
  end
endmodule
//@rule 7.4.3-array-copy-element-types
module r_7_4_3_array_copy_element_types;
  logic [3:0] a [2] = '{4'h1, 4'h2}; logic [3:0] b [2];
  initial begin b = a; `CHK("7.4.3-array-copy-element-types", b[1] == 2) end
endmodule
//@rule 7.4.4-memory
module r_7_4_4_memory;
  logic [7:0] mem [0:15]; integer i;
  initial begin
    for (i = 0; i < 16; i = i + 1) mem[i] = i * 3;
    `CHK("7.4.4-memory", mem[5] == 15 && mem[15] == 45 && mem[3][3:0] == 4'h9)
  end
endmodule
//@rule 7.4.4-memory-wide-word-bit
module r_7_4_4_memory_wide_word_bit;
  logic [31:0] mem [4]; 
  initial begin mem[2] = 32'h8000_0001; mem[2][5] = 1; `CHK("7.4.4-memory-wide-word-bit", mem[2] == 32'h8000_0021 && mem[2][31] == 1 && mem[3] === 32'bx) end
endmodule
//@rule 7.4.5-multidim
module r_7_4_5_multidim;
  int m [3][4]; logic [7:0] n [2][2][2]; bit [3:0][1:0] p [2];
  initial begin
    for (int i = 0; i < 3; i++) for (int j = 0; j < 4; j++) m[i][j] = i * 10 + j;
    n[1][0][1] = 8'hAB; p[1][2] = 2'b11;
    `CHK("7.4.5-multidim", m[2][3] == 23 && m[1][0] == 10 && n[1][0][1] == 8'hAB && p[1][2] == 3 && $dimensions(m) == 3 && $dimensions(p) == 3)
  end
endmodule
//@rule 7.4.5-multidim-copy-row
module r_7_4_5_multidim_copy_row;
  int m [2][3]; int r [3];
  initial begin m[1] = '{7, 8, 9}; r = m[1]; `CHK("7.4.5-multidim-copy-row", r[2] == 9 && m[1][0] == 7) end
endmodule
//@rule 7.4.6-indexing
module r_7_4_6_indexing;
  logic [15:0] v = 16'hABCD; logic [3:0] n; int i = 4;
  initial begin
    n = v[i +: 4];
    `CHK("7.4.6-indexing", v[7:0] == 8'hCD && v[0 +: 8] == 8'hCD && v[15 -: 8] == 8'hAB && n == 4'hC && v[i] == 0 && v[i+1] == 0 && v[i-1] == 1)
  end
endmodule
//@rule 7.4.6-indexed-part-select-dir
module r_7_4_6_indexed_part_select_dir;
  logic [0:15] v = 16'hABCD;
  initial `CHK("7.4.6-indexed-part-select-dir", v[0 +: 8] == 8'hAB && v[15 -: 8] == 8'hCD && v[4 +: 4] == 4'hB)
endmodule
//@rule 7.4.6-part-select-write
module r_7_4_6_part_select_write;
  logic [15:0] v = 16'h0000; int i = 8;
  initial begin v[7:4] = 4'hF; v[i +: 4] = 4'h3; v[15 -: 2] = 2'b11; `CHK("7.4.6-part-select-write", v == 16'hC3F0) end
endmodule
//@rule 7.4.6-x-index-select
module r_7_4_6_x_index_select;
  logic [7:0] v = 8'hFF; logic [2:0] i = 3'bx1x; logic r;
  initial begin r = v[i]; `CHK("7.4.6-x-index-select", r === 1'bx) end
endmodule
//@rule 7.4.6-x-index-write
module r_7_4_6_x_index_write;
  logic [7:0] v = 8'hF0; logic [2:0] i = 3'bx1x;
  initial begin v[i] = 1'b1; `CHK("7.4.6-x-index-write", v == 8'hF0) end
endmodule
//@neg 7.4.6-part-select-nonconst-width
module n; logic [7:0] v; int a, b; logic [3:0] r; initial r = v[a:b]; endmodule
//@neg 7.4.6-part-select-reversed
module n; logic [7:0] v; logic [3:0] r; initial r = v[0:3]; endmodule
//@rule 7.4.6-signed-index
module r_7_4_6_signed_index;
  int a [-2:2]; int i = -1;
  initial begin a[-2] = 1; a[i] = 2; a[2] = 3; `CHK("7.4.6-signed-index", a[-2] == 1 && a[-1] == 2 && a[2] == 3) end
endmodule
//@rule 7.5-dyn-array
module r_7_5_dyn_array;
  int d []; int e [];
  initial begin
    `CHK("7.5-dyn-array", d.size() == 0)
    d = new[4]; d[3] = 7;
  end
endmodule
//@rule 7.5.1-new
module r_7_5_1_new;
  int d []; int e [];
  initial begin
    d = new[3]; d[0] = 1; d[1] = 2; d[2] = 3;
    e = new[5](d);
    `CHK("7.5.1-new", d.size() == 3 && e.size() == 5 && e[0] == 1 && e[2] == 3 && e[3] == 0 && e[4] == 0)
  end
endmodule
//@rule 7.5.1-new-shrink
module r_7_5_1_new_shrink;
  int d []; 
  initial begin d = new[4]; d[0] = 5; d[1] = 6; d[2] = 7; d[3] = 8; d = new[2](d); `CHK("7.5.1-new-shrink", d.size() == 2 && d[1] == 6) end
endmodule
//@rule 7.5.1-new-init-values
module r_7_5_1_new_init_values;
  logic [3:0] d []; string s [];
  initial begin d = new[2]; s = new[2]; `CHK("7.5.1-new-init-values", d[0] === 4'bx && s[1] == "") end
endmodule
//@rule 7.5.1-new-from-same
module r_7_5_1_new_from_same;
  int d [];
  initial begin d = new[2]; d[0] = 1; d[1] = 2; d = new[4](d); `CHK("7.5.1-new-from-same", d.size() == 4 && d[0] == 1 && d[1] == 2 && d[3] == 0) end
endmodule
//@rule 7.5.2-size
module r_7_5_2_size;
  int d []; int n;
  initial begin n = d.size(); d = new[7]; `CHK("7.5.2-size", n == 0 && d.size() == 7 && d.size == 7 && $size(d) == 7) end
endmodule
//@rule 7.5.3-delete
module r_7_5_3_delete;
  int d [];
  initial begin d = new[7]; d.delete(); `CHK("7.5.3-delete", d.size() == 0) end
endmodule
//@rule 7.5-dyn-array-copy
module r_7_5_dyn_array_copy;
  int a [], b [];
  initial begin a = new[3]; a[0] = 1; b = a; b[0] = 9; `CHK("7.5-dyn-array-copy", a[0] == 1 && b[0] == 9 && b.size() == 3) end
endmodule
//@rule 7.5-dyn-array-literal
module r_7_5_dyn_array_literal;
  int a [] = '{1, 2, 3}; int b [];
  initial begin b = '{4, 5}; `CHK("7.5-dyn-array-literal", a.size() == 3 && a[2] == 3 && b.size() == 2 && b[1] == 5) end
endmodule
//@rule 7.5-dyn-array-nested
module r_7_5_dyn_array_nested;
  int a [][]; 
  initial begin a = new[2]; a[0] = new[3]; a[1] = new[1]; a[0][2] = 5; `CHK("7.5-dyn-array-nested", a[0].size() == 3 && a[1].size() == 1 && a[0][2] == 5) end
endmodule
//@rule 7.5-dyn-array-oob
module r_7_5_dyn_array_oob;
  int a []; int r;
  initial begin a = new[2]; r = a[5]; a[7] = 1; `CHK("7.5-dyn-array-oob", r == 0 && a.size() == 2) end
endmodule
//@rule 7.5-dyn-array-eq
module r_7_5_dyn_array_eq;
  int a [] = '{1, 2}; int b [] = '{1, 2}; int c [] = '{1, 3};
  initial `CHK("7.5-dyn-array-eq", a == b && a != c)
endmodule
//@rule 7.6-array-assign-fixed-dyn
module r_7_6_array_assign_fixed_dyn;
  int f [3] = '{1, 2, 3}; int d []; int g [3];
  initial begin d = f; g = d; `CHK("7.6-array-assign-fixed-dyn", d.size() == 3 && d[1] == 2 && g[2] == 3) end
endmodule
//@rule 7.6-array-assign-dyn-size-mismatch
module r_7_6_array_assign_dyn_size_mismatch;
  int f [3]; int d [] = '{1, 2}; int q [$] = '{1, 2, 3, 4}; int e [] = '{7, 8, 9};
  // a source of a different size is a run-time error (reported, the run goes on) and no assignment is made
  initial begin
    f = '{5, 5, 5};
    f = d;
    `CHK("7.6-array-assign-dyn-size-mismatch/dyn", f[0] == 5 && f[1] == 5 && f[2] == 5)
    f = q;
    `CHK("7.6-array-assign-dyn-size-mismatch/queue", f[0] == 5 && f[1] == 5 && f[2] == 5)
    f = e;
    `CHK("7.6-array-assign-dyn-size-mismatch/match", f[0] == 7 && f[1] == 8 && f[2] == 9)
  end
endmodule
//@rule 7.6-array-assign-queue
module r_7_6_array_assign_queue;
  int q [$] = '{1, 2, 3}; int d []; int f [3];
  initial begin d = q; f = q; `CHK("7.6-array-assign-queue", d.size() == 3 && d[2] == 3 && f[0] == 1) end
endmodule
//@rule 7.6-array-assign-elem-conv
module r_7_6_array_assign_elem_conv;
  int a [3]; byte b [3] = '{1, 2, 3};
  initial begin foreach (b[i]) a[i] = b[i]; `CHK("7.6-array-assign-elem-conv", a[2] == 3) end
endmodule
//@neg 7.6-array-assign-different-elem-type
module n; int a [3]; byte b [3]; initial a = b; endmodule
//@rule 7.7-array-args
module r_7_7_array_args;
  function automatic int sum(int a [4]); int s = 0; foreach (a[i]) s += a[i]; return s; endfunction
  function automatic int sumd(int a []); int s = 0; foreach (a[i]) s += a[i]; return s; endfunction
  function automatic void mod(ref int a [4]); a[0] = 99; endfunction
  function automatic void outp(output int a [2]); a = '{5, 6}; endfunction
  int x [4] = '{1, 2, 3, 4}; int d [] = '{10, 20}; int o [2];
  initial begin
    `CHK("7.7-array-args", sum(x) == 10 && sumd(d) == 30 && sumd(x) == 10)
    mod(x); outp(o);
  end
endmodule
//@rule 7.7-array-args-ref-effect
module r_7_7_array_args_ref;
  function automatic void mod(ref int a [4]); a[0] = 99; endfunction
  function automatic void outp(output int a [2]); a = '{5, 6}; endfunction
  int x [4] = '{1, 2, 3, 4}; int o [2];
  initial begin mod(x); outp(o); `CHK("7.7-array-args-ref-effect", x[0] == 99 && o[1] == 6) end
endmodule
//@rule 7.7-array-return
module r_7_7_array_return;
  typedef int arr_t [3];
  function arr_t mk(int s); arr_t r; foreach (r[i]) r[i] = s + i; return r; endfunction
  arr_t a;
  initial begin a = mk(5); `CHK("7.7-array-return", a[0] == 5 && a[2] == 7) end
endmodule
//@rule 7.7-array-arg-by-value-copy
module r_7_7_array_arg_by_value_copy;
  function automatic int f(int a [3]); a[0] = 100; return a[0]; endfunction
  int x [3] = '{1, 2, 3}; int r;
  initial begin r = f(x); `CHK("7.7-array-arg-by-value-copy", r == 100 && x[0] == 1) end
endmodule
//@rule 7.11-query-functions
module r_7_11_query_functions;
  logic [7:0] a; int b [2:5]; logic [3:0][1:0] c [3][4:1]; int d []; int q [$];
  initial begin
    d = new[3];
    `CHK("7.11-query-functions", $left(a) == 7 && $right(a) == 0 && $low(a) == 0 && $high(a) == 7 && $increment(a) == 1 && $size(a) == 8 && $left(b) == 2 && $right(b) == 5 && $low(b) == 2 && $high(b) == 5 && $increment(b) == -1 && $size(b) == 4 && $size(d) == 3 && $dimensions(c) == 4 && $unpacked_dimensions(c) == 2 && $size(c, 2) == 4 && $left(c, 3) == 3 && $dimensions(d) == 2 && $dimensions(a) == 1 && $dimensions(int) == 1)
  end
endmodule
//@rule 7.11-query-functions-dim-params
module r_7_11_query_functions_dim;
  logic [3:0][1:0] c [3][4:1];
  initial `CHK("7.11-query-functions-dim-params", $size(c, 1) == 3 && $size(c, 2) == 4 && $size(c, 3) == 4 && $size(c, 4) == 2 && $left(c, 2) == 4 && $right(c, 2) == 1 && $increment(c, 3) == 1 && $low(c, 2) == 1 && $high(c, 2) == 4)
endmodule
//@rule 7.11-bits
module r_7_11_bits;
  typedef struct { logic [3:0] a; bit [7:0] b; } s_t; int x [3]; s_t s;
  initial `CHK("7.11-bits", $bits(s) == 12 && $bits(x) == 96 && $bits(int) == 32 && $bits(s_t) == 12 && $bits(s.a) == 4 && $bits(4'b0) == 4)
endmodule
//@rule 7.11-array-query-type
module r_7_11_array_query_type;
  typedef logic [9:0] t_t; int d []; 
  initial `CHK("7.11-array-query-type", $size(t_t) == 10 && $left(t_t) == 9 && $high(t_t) == 9)
endmodule
//@rule 7.11-array-query-queue
module r_7_11_array_query_queue;
  int q [$] = '{1, 2, 3};
  initial `CHK("7.11-array-query-queue", $size(q) == 3 && $left(q) == 0 && $right(q) == 2 && $low(q) == 0 && $high(q) == 2)
endmodule
