`include "chk.svh"
//@rule 7.12.1-find
module r_7_12_1_find;
  int a [] = '{9, 4, 6, 3, 8}; int r [$];
  initial begin
    r = a.find with (item > 5);
    `CHK("7.12.1-find", r.size() == 3 && r[0] == 9 && r[1] == 6 && r[2] == 8)
  end
endmodule
//@rule 7.12.1-find-index
module r_7_12_1_find_index;
  int a [] = '{9, 4, 6, 3, 8}; int r [$];
  initial begin r = a.find_index with (item > 5); `CHK("7.12.1-find-index", r.size() == 3 && r[0] == 0 && r[1] == 2 && r[2] == 4) end
endmodule
//@rule 7.12.1-find-first
module r_7_12_1_find_first;
  int a [] = '{9, 4, 6, 3, 8}; int r [$], e [$];
  initial begin r = a.find_first with (item < 5); e = a.find_first with (item > 100); `CHK("7.12.1-find-first", r.size() == 1 && r[0] == 4 && e.size() == 0) end
endmodule
//@rule 7.12.1-find-first-index
module r_7_12_1_find_first_index;
  int a [] = '{9, 4, 6, 3, 8}; int r [$], e [$];
  initial begin r = a.find_first_index with (item < 5); e = a.find_first_index with (item > 100); `CHK("7.12.1-find-first-index", r.size() == 1 && r[0] == 1 && e.size() == 0) end
endmodule
//@rule 7.12.1-find-last
module r_7_12_1_find_last;
  int a [] = '{9, 4, 6, 3, 8}; int r [$];
  initial begin r = a.find_last with (item < 5); `CHK("7.12.1-find-last", r.size() == 1 && r[0] == 3) end
endmodule
//@rule 7.12.1-find-last-index
module r_7_12_1_find_last_index;
  int a [] = '{9, 4, 6, 3, 8}; int r [$];
  initial begin r = a.find_last_index with (item < 5); `CHK("7.12.1-find-last-index", r.size() == 1 && r[0] == 3) end
endmodule
//@rule 7.12.1-min-max
module r_7_12_1_min_max;
  int a [] = '{9, 4, 6, 3, 8}; int mn [$], mx [$]; int e [] ; int em [$];
  initial begin mn = a.min(); mx = a.max(); em = e.min(); `CHK("7.12.1-min-max", mn.size() == 1 && mn[0] == 3 && mx[0] == 9 && em.size() == 0) end
endmodule
//@rule 7.12.1-min-max-with
module r_7_12_1_min_max_with;
  int a [] = '{9, 4, 6, 3, 8}; int mn [$];
  initial begin mn = a.min(x) with (x % 5); `CHK("7.12.1-min-max-with", mn.size() == 1 && mn[0] == 6) end
endmodule
//@rule 7.12.1-min-max-with-val
module r_7_12_1_min_max_with_val;
  int a [] = '{9, 4, 6, 3, 8}; int mx [$];
  initial begin mx = a.max(x) with (-x); `CHK("7.12.1-min-max-with-val", mx.size() == 1 && mx[0] == 3) end
endmodule
//@rule 7.12.1-unique
module r_7_12_1_unique;
  int a [] = '{1, 3, 1, 5, 3}; int r [$];
  initial begin r = a.unique(); `CHK("7.12.1-unique", r.size() == 3 && r[0] == 1 && r[1] == 3 && r[2] == 5) end
endmodule
//@rule 7.12.1-unique-index
module r_7_12_1_unique_index;
  int a [] = '{1, 3, 1, 5, 3}; int r [$];
  initial begin r = a.unique_index(); `CHK("7.12.1-unique-index", r.size() == 3 && r[0] == 0 && r[1] == 1 && r[2] == 3) end
endmodule
//@rule 7.12.1-unique-with
module r_7_12_1_unique_with;
  int a [] = '{1, 3, 11, 5, 13}; int r [$];
  initial begin r = a.unique with (item % 10); `CHK("7.12.1-unique-with", r.size() == 3 && r[0] == 1 && r[1] == 3 && r[2] == 5) end
endmodule
//@rule 7.12.1-find-on-queue-struct
module r_7_12_1_find_on_queue_struct;
  typedef struct { int id; string n; } p_t; p_t q [$]; p_t r [$]; int idx [$];
  initial begin
    q.push_back('{1, "a"}); q.push_back('{2, "b"}); q.push_back('{3, "c"});
    r = q.find(p) with (p.id >= 2); idx = q.find_index with (item.n == "c");
    `CHK("7.12.1-find-on-queue-struct", r.size() == 2 && r[0].n == "b" && idx.size() == 1 && idx[0] == 2)
  end
endmodule
//@rule 7.12.1-find-fixed-assoc
module r_7_12_1_find_fixed_assoc;
  int f [4] = '{1, 2, 3, 4}; int m [string]; int r [$]; string idx [$];
  initial begin
    m["a"] = 5; m["b"] = 1; r = f.find with (item > 2); idx = m.find_index with (item > 2);
    `CHK("7.12.1-find-fixed-assoc", r.size() == 2 && idx.size() == 1 && idx[0] == "a")
  end
endmodule
//@rule 7.12.2-reverse
module r_7_12_2_reverse;
  int a [] = '{1, 2, 3, 4};
  initial begin a.reverse(); `CHK("7.12.2-reverse", a[0] == 4 && a[1] == 3 && a[2] == 2 && a[3] == 1) end
endmodule
//@rule 7.12.2-sort
module r_7_12_2_sort;
  int a [] = '{9, 4, 6, 3, 8}; int q [$] = '{5, 1, 4};
  initial begin a.sort(); q.sort(); `CHK("7.12.2-sort", a[0] == 3 && a[1] == 4 && a[2] == 6 && a[3] == 8 && a[4] == 9 && q[0] == 1 && q[2] == 5) end
endmodule
//@rule 7.12.2-rsort
module r_7_12_2_rsort;
  int a [] = '{9, 4, 6, 3, 8};
  initial begin a.rsort(); `CHK("7.12.2-rsort", a[0] == 9 && a[1] == 8 && a[4] == 3) end
endmodule
//@rule 7.12.2-sort-with
module r_7_12_2_sort_with;
  string s [] = '{"ccc", "a", "bb"}; int a [] = '{-3, 1, -2};
  initial begin s.sort(x) with (x.len()); a.sort with (item * item); `CHK("7.12.2-sort-with", s[0] == "a" && s[1] == "bb" && s[2] == "ccc" && a[0] == 1 && a[1] == -2 && a[2] == -3) end
endmodule
//@rule 7.12.2-sort-fixed
module r_7_12_2_sort_fixed;
  int a [4] = '{4, 2, 3, 1};
  initial begin a.sort(); `CHK("7.12.2-sort-fixed", a[0] == 1 && a[3] == 4) end
endmodule
//@rule 7.12.2-sort-signed
module r_7_12_2_sort_signed;
  int a [] = '{3, -1, 2, -5}; byte b [] = '{8'hFF, 1};
  initial begin a.sort(); b.sort(); `CHK("7.12.2-sort-signed", a[0] == -5 && a[3] == 3 && b[0] == -1) end
endmodule
//@rule 7.12.2-shuffle
module r_7_12_2_shuffle;
  int a [] = '{1, 2, 3, 4, 5, 6, 7, 8}; int s = 0;
  initial begin a.shuffle(); foreach (a[i]) s += a[i]; a.sort(); `CHK("7.12.2-shuffle", s == 36 && a.size() == 8 && a[0] == 1 && a[7] == 8) end
endmodule
//@rule 7.12.2-sort-struct-with
module r_7_12_2_sort_struct_with;
  typedef struct { int k; string n; } p_t; p_t q [$];
  initial begin
    q.push_back('{3, "c"}); q.push_back('{1, "a"}); q.push_back('{2, "b"});
    q.sort with (item.k);
    `CHK("7.12.2-sort-struct-with", q[0].n == "a" && q[1].n == "b" && q[2].n == "c")
  end
endmodule
//@rule 7.12.3-sum
module r_7_12_3_sum;
  int a [] = '{1, 2, 3, 4}; int e []; byte b [] = '{100, 100, 100}; int s, es; int sb;
  initial begin s = a.sum(); es = e.sum(); sb = b.sum(); `CHK("7.12.3-sum", s == 10 && es == 0 && sb == 44) end
endmodule
//@rule 7.12.3-sum-with
module r_7_12_3_sum_with;
  int a [] = '{1, 2, 3, 4}; int s; byte b [] = '{100, 100, 100}; int sb; 
  initial begin s = a.sum with (item * 2); sb = b.sum with (int'(item)); `CHK("7.12.3-sum-with", s == 20 && sb == 300) end
endmodule
//@rule 7.12.3-sum-with-bool
module r_7_12_3_sum_with_bool;
  int a [] = '{1, 2, 3, 4}; int s;
  initial begin s = a.sum with (int'(item > 2)); `CHK("7.12.3-sum-with-bool", s == 2) end
endmodule
//@rule 7.12.3-product
module r_7_12_3_product;
  int a [] = '{1, 2, 3, 4}; int p;
  initial begin p = a.product(); `CHK("7.12.3-product", p == 24) end
endmodule
//@rule 7.12.3-and-or-xor
module r_7_12_3_and_or_xor;
  logic [7:0] a [] = '{8'hF3, 8'h3C, 8'h7E}; logic [7:0] x, y, z;
  initial begin x = a.and(); y = a.or(); z = a.xor(); `CHK("7.12.3-and-or-xor", x == 8'h30 && y == 8'hFF && z == (8'hF3 ^ 8'h3C ^ 8'h7E)) end
endmodule
//@rule 7.12.3-reduction-with
module r_7_12_3_reduction_with;
  int a [] = '{1, 2, 3}; int r;
  initial begin r = a.xor with (item + 1); `CHK("7.12.3-reduction-with", r == (2 ^ 3 ^ 4)) end
endmodule
//@rule 7.12.3-sum-4state
module r_7_12_3_sum_4state;
  logic [3:0] a [] = '{4'd1, 4'd2}; logic [3:0] s; logic [7:0] s8;
  initial begin s = a.sum(); s8 = a.sum() with (8'(item)); `CHK("7.12.3-sum-4state", s == 3 && s8 == 3) end
endmodule
//@rule 7.12.3-sum-width-element
module r_7_12_3_sum_width_element;
  bit [3:0] a [] = '{4'd9, 4'd9}; int s;
  initial begin s = a.sum(); `CHK("7.12.3-sum-width-element", s == 2) end
endmodule
//@rule 7.12.4-iterator-index
module r_7_12_4_iterator_index;
  int a [] = '{5, 6, 7, 8}; int r [$]; int s;
  initial begin
    r = a.find with (item.index > 1); s = a.sum with (item.index * item);
    `CHK("7.12.4-iterator-index", r.size() == 2 && r[0] == 7 && s == 0*5 + 1*6 + 2*7 + 3*8)
  end
endmodule
//@rule 7.12.4-iterator-index-dim
module r_7_12_4_iterator_index_dim;
  int a [3][2] = '{'{1, 2}, '{3, 4}, '{5, 6}}; int s;
  initial begin s = a.sum with (item.sum with (item.index * 0 + item)); `CHK("7.12.4-iterator-index-dim", s == 21) end
endmodule
//@rule 7.12.4-iterator-custom-name
module r_7_12_4_iterator_custom_name;
  int a [] = '{5, 6, 7, 8}; int r [$];
  initial begin r = a.find(x) with (x.index == 2); `CHK("7.12.4-iterator-custom-name", r.size() == 1 && r[0] == 7) end
endmodule
//@rule 7.12.4-index-on-assoc
module r_7_12_4_index_on_assoc;
  int a [string]; int r [$];
  initial begin a["x"] = 1; a["y"] = 2; r = a.find with (item.index == "y"); `CHK("7.12.4-index-on-assoc", r.size() == 1 && r[0] == 2) end
endmodule
//@rule 7.12-method-on-queue-chain
module r_7_12_method_on_queue_chain;
  int q [$] = '{5, 3, 9, 3}; int u [$]; int s;
  initial begin u = q.unique(); u.sort(); s = u.sum(); `CHK("7.12-method-on-queue-chain", s == 17 && u.size() == 3 && u[0] == 3) end
endmodule
//@rule 7.12-map-with-string
module r_7_12_map_with_string;
  string a [] = '{"x", "yy"}; int s;
  initial begin s = a.sum with (item.len()); `CHK("7.12-map-with-string", s == 3) end
endmodule
//@rule 7.12-method-with-func-call
module r_7_12_method_with_func_call;
  function automatic bit even(int x); return (x % 2) == 0; endfunction
  int a [] = '{1, 2, 3, 4}; int r [$];
  initial begin r = a.find with (even(item)); `CHK("7.12-method-with-func-call", r.size() == 2 && r[0] == 2 && r[1] == 4) end
endmodule
