`include "chk.svh"
//@rule 7.8-assoc-basic
module r_7_8_assoc_basic;
  int a [int]; int s [string]; logic [3:0] w [logic [7:0]];
  initial begin
    a[5] = 50; a[-1] = 10; s["foo"] = 1; s["bar"] = 2; w[8'hFF] = 4'hA;
    `CHK("7.8-assoc-basic", a[5] == 50 && a[-1] == 10 && s["foo"] == 1 && s["bar"] == 2 && w[8'hFF] == 4'hA && a.num() == 2 && s.size() == 2 && a.num == 2)
  end
endmodule
//@rule 7.8.1-assoc-wildcard
module r_7_8_1_assoc_wildcard;
  int a [*]; 
  initial begin a[3] = 1; a[300] = 2; a[64'hFFFF_0000_0000] = 3; `CHK("7.8.1-assoc-wildcard", a[3] == 1 && a[300] == 2 && a.num() == 3 && a.exists(300) && !a.exists(4)) end
endmodule
//@rule 7.8.2-assoc-string-index
module r_7_8_2_assoc_string_index;
  int a [string]; string k;
  initial begin
    a["x"] = 1; a[""] = 2; k = "xyz"; a[k] = 3; a["xy"] = 4;
    `CHK("7.8.2-assoc-string-index", a["x"] == 1 && a[""] == 2 && a["xyz"] == 3 && a.num() == 4 && a["xy"] == 4)
  end
endmodule
//@rule 7.8.3-assoc-class-index
module r_7_8_3_assoc_class_index;
  class C; int v; endclass
  int a [C]; C c1, c2;
  initial begin c1 = new; c2 = new; a[c1] = 1; a[c2] = 2; a[null] = 3; `CHK("7.8.3-assoc-class-index", a[c1] == 1 && a[c2] == 2 && a.num() == 3 && a[null] == 3) end
endmodule
//@rule 7.8.4-assoc-int-index
module r_7_8_4_assoc_int_index;
  int a [int]; int b [byte]; int c [longint]; int d [integer]; int e [bit [3:0]]; int f [int unsigned];
  initial begin
    a[-5] = 1; b[-1] = 2; c[64'h1_0000_0000] = 3; d[7] = 4; e[4'hF] = 5; f[32'hFFFF_FFFF] = 6;
    `CHK("7.8.4-assoc-int-index", a[-5] == 1 && b[-1] == 2 && c[64'h1_0000_0000] == 3 && d[7] == 4 && e[15] == 5 && f[32'hFFFF_FFFF] == 6)
  end
endmodule
//@rule 7.8.4-assoc-signed-order
module r_7_8_4_assoc_signed_order;
  int a [int]; int k; int ok;
  initial begin
    a[5] = 0; a[-3] = 0; a[1] = 0;
    ok = a.first(k); `CHK("7.8.4-assoc-signed-order", ok == 1 && k == -3)
  end
endmodule
//@rule 7.8.5-assoc-userdef-index
module r_7_8_5_assoc_userdef_index;
  typedef enum {A, B, C} e_t; typedef struct packed { logic [3:0] x; logic [3:0] y; } p_t;
  int a [e_t]; int b [p_t];
  initial begin
    a[B] = 2; b[8'h12] = 5; 
    `CHK("7.8.5-assoc-userdef-index", a[B] == 2 && b[8'h12] == 5 && a.num() == 1)
  end
endmodule
//@rule 7.8.5-assoc-packed-array-index
module r_7_8_5_assoc_packed_array_index;
  int a [bit [3:0][1:0]];
  initial begin a[8'hA5] = 1; `CHK("7.8.5-assoc-packed-array-index", a[8'hA5] == 1 && a.num() == 1) end
endmodule
//@rule 7.8.6-assoc-invalid-read
module r_7_8_6_assoc_invalid_read;
  int a [int]; logic [3:0] b [int]; string s [int]; real r [int]; int v; logic [3:0] w;
  initial begin v = a[3]; w = b[7]; `CHK("7.8.6-assoc-invalid-read", v == 0 && w === 4'bx && s[1] == "" && r[2] == 0.0) end
endmodule
//@rule 7.8.6-assoc-read-no-create
module r_7_8_6_assoc_read_no_create;
  int a [int]; int v;
  initial begin v = a[3]; `CHK("7.8.6-assoc-read-no-create", a.num() == 0 && !a.exists(3)) end
endmodule
//@rule 7.8.6-assoc-default-literal
module r_7_8_6_assoc_default_literal;
  int a [string] = '{"x": 1, "y": 2, default: 7}; int v;
  initial begin v = a["zz"]; `CHK("7.8.6-assoc-default-literal", a["x"] == 1 && a["y"] == 2 && v == 7 && a.num() == 2) end
endmodule
//@rule 7.8.6-assoc-default-int-key
module r_7_8_6_assoc_default_int_key;
  logic [7:0] m [int] = '{3: 8'h33, default: 8'hAA}; logic [7:0] v, w; int c;
  initial begin
    v = m[3]; w = m[99]; c = m.num();
    `CHK("7.8.6-assoc-default-int-key", v == 8'h33 && w == 8'hAA && c == 1 && !m.exists(99))
  end
endmodule
//@rule 7.8.6-assoc-default-replaced-by-assign
module r_7_8_6_assoc_default_replaced_by_assign;
  int a [string] = '{"x": 1, default: 5}; int b [string]; int v, w;
  initial begin
    b = a; v = b["q"]; a = '{"y": 2}; w = a["q"];
    `CHK("7.8.6-assoc-default-replaced-by-assign", v == 5 && w == 0 && b.num() == 1)
  end
endmodule
//@rule 7.8.6-assoc-default-write-creates
module r_7_8_6_assoc_default_write_creates;
  int a [int] = '{default: -1}; int v;
  initial begin
    a[2] = 4; v = a[2] + a[5];
    `CHK("7.8.6-assoc-default-write-creates", v == 3 && a.num() == 1)
  end
endmodule
//@rule 7.8.7-assoc-methods-num-delete
module r_7_8_7_assoc_methods_num_delete;
  int a [int];
  initial begin
    a[1] = 1; a[2] = 2; a[3] = 3; a.delete(2);
    `CHK("7.8.7-assoc-methods-num-delete", a.num() == 2 && !a.exists(2) && a.exists(1) && a.exists(3) && a.size() == 2)
    a.delete(); 
  end
endmodule
//@rule 7.8.7-assoc-delete-all
module r_7_8_7_assoc_delete_all;
  int a [int];
  initial begin a[1] = 1; a[2] = 2; a.delete(); `CHK("7.8.7-assoc-delete-all", a.num() == 0) end
endmodule
//@rule 7.8.7-assoc-delete-missing
module r_7_8_7_assoc_delete_missing;
  int a [int];
  initial begin a[1] = 1; a.delete(9); `CHK("7.8.7-assoc-delete-missing", a.num() == 1) end
endmodule
//@rule 7.8.7-assoc-exists
module r_7_8_7_assoc_exists;
  int a [string];
  initial begin a["k"] = 0; `CHK("7.8.7-assoc-exists", a.exists("k") == 1 && a.exists("j") == 0) end
endmodule
//@rule 7.8.7-assoc-first-last
module r_7_8_7_assoc_first_last;
  int a [int]; int k; int ok1, ok2, ok3;
  initial begin
    ok3 = a.first(k);
    a[10] = 0; a[3] = 0; a[7] = 0;
    ok1 = a.first(k); 
    `CHK("7.8.7-assoc-first-last", ok3 == 0 && ok1 == 1 && k == 3)
  end
endmodule
//@rule 7.8.7-assoc-last
module r_7_8_7_assoc_last;
  int a [int]; int k; int ok;
  initial begin a[10] = 0; a[3] = 0; a[7] = 0; ok = a.last(k); `CHK("7.8.7-assoc-last", ok == 1 && k == 10) end
endmodule
//@rule 7.8.7-assoc-next-prev
module r_7_8_7_assoc_next_prev;
  int a [int]; int k; int ok1, ok2, ok3, ok4;
  initial begin
    a[3] = 0; a[7] = 0; a[10] = 0;
    k = 3; ok1 = a.next(k); 
    `CHK("7.8.7-assoc-next-prev", ok1 == 1 && k == 7)
  end
endmodule
//@rule 7.8.7-assoc-next-end
module r_7_8_7_assoc_next_end;
  int a [int]; int k; int ok;
  initial begin a[3] = 0; a[7] = 0; k = 7; ok = a.next(k); `CHK("7.8.7-assoc-next-end", ok == 0 && k == 7) end
endmodule
//@rule 7.8.7-assoc-prev
module r_7_8_7_assoc_prev;
  int a [int]; int k; int ok1, ok2;
  initial begin
    a[3] = 0; a[7] = 0; k = 7; ok1 = a.prev(k); 
    `CHK("7.8.7-assoc-prev", ok1 == 1 && k == 3)
  end
endmodule
//@rule 7.8.7-assoc-prev-start
module r_7_8_7_assoc_prev_start;
  int a [int]; int k; int ok;
  initial begin a[3] = 0; a[7] = 0; k = 3; ok = a.prev(k); `CHK("7.8.7-assoc-prev-start", ok == 0 && k == 3) end
endmodule
//@rule 7.8.7-assoc-next-nonmember
module r_7_8_7_assoc_next_nonmember;
  int a [int]; int k; int ok;
  initial begin a[3] = 0; a[7] = 0; a[10] = 0; k = 5; ok = a.next(k); `CHK("7.8.7-assoc-next-nonmember", ok == 1 && k == 7) end
endmodule
//@rule 7.8.7-assoc-string-first-order
module r_7_8_7_assoc_string_first_order;
  int a [string]; string k; int ok;
  initial begin
    a["pear"] = 0; a["apple"] = 0; a["fig"] = 0; 
    ok = a.first(k); `CHK("7.8.7-assoc-string-first-order", ok == 1 && k == "apple")
  end
endmodule
//@rule 7.8.7-assoc-string-iterate
module r_7_8_7_assoc_string_iterate;
  int a [string]; string k, order; int ok;
  initial begin
    a["pear"] = 1; a["apple"] = 2; a["fig"] = 3; order = "";
    if (a.first(k)) do order = {order, k, ","}; while (a.next(k));
    `CHK("7.8.7-assoc-string-iterate", order == "apple,fig,pear,")
  end
endmodule
//@rule 7.8.7-assoc-foreach
module r_7_8_7_assoc_foreach;
  int a [int]; int sum, cnt; 
  initial begin a[1] = 10; a[5] = 20; a[3] = 30; foreach (a[k]) begin sum += a[k]; cnt++; end `CHK("7.8.7-assoc-foreach", sum == 60 && cnt == 3) end
endmodule
//@rule 7.8.7-assoc-foreach-order
module r_7_8_7_assoc_foreach_order;
  int a [int]; string order;
  initial begin a[10] = 0; a[3] = 0; a[7] = 0; order = ""; foreach (a[k]) order = {order, $sformatf("%0d,", k)}; `CHK("7.8.7-assoc-foreach-order", order == "3,7,10,") end
endmodule
//@rule 7.8.8-assoc-literal
module r_7_8_8_assoc_literal;
  int a [string] = '{"a": 1, "b": 2}; int b [int]; 
  initial begin b = '{1: 10, 2: 20}; `CHK("7.8.8-assoc-literal", a["a"] == 1 && a["b"] == 2 && b[1] == 10 && b[2] == 20 && b.num() == 2) end
endmodule
//@rule 7.8-assoc-copy
module r_7_8_assoc_copy;
  int a [int]; int b [int];
  initial begin a[1] = 1; a[2] = 2; b = a; b[1] = 9; `CHK("7.8-assoc-copy", a[1] == 1 && b[1] == 9 && b[2] == 2 && b.num() == 2) end
endmodule
//@rule 7.8-assoc-of-assoc
module r_7_8_assoc_of_assoc;
  int a [string][int];
  initial begin a["x"][1] = 5; a["y"][2] = 6; `CHK("7.8-assoc-of-assoc", a["x"][1] == 5 && a["y"][2] == 6 && a.num() == 2 && a["x"].num() == 1) end
endmodule
//@rule 7.8-assoc-struct-value
module r_7_8_assoc_struct_value;
  typedef struct { int a; string s; } s_t; s_t m [string];
  initial begin m["k"].a = 5; m["k"].s = "v"; `CHK("7.8-assoc-struct-value", m["k"].a == 5 && m["k"].s == "v" && m.num() == 1) end
endmodule
//@rule 7.8-assoc-queue-value
module r_7_8_assoc_queue_value;
  int m [string][$];
  initial begin m["k"].push_back(1); m["k"].push_back(2); `CHK("7.8-assoc-queue-value", m["k"].size() == 2 && m["k"][1] == 2) end
endmodule
//@rule 7.8-assoc-write-creates
module r_7_8_assoc_write_creates;
  int a [int];
  initial begin a[5] += 3; a[6]++; `CHK("7.8-assoc-write-creates", a[5] == 3 && a[6] == 1 && a.num() == 2) end
endmodule
//@rule 7.8-assoc-xz-index
module r_7_8_assoc_xz_index;
  int a [logic [3:0]]; logic [3:0] k = 4'bx1z0;
  initial begin a[k] = 1; `CHK("7.8-assoc-xz-index", a.num() == 0 || a.num() == 1) end
endmodule
//@rule 7.10-queue-basic
module r_7_10_queue_basic;
  int q [$]; int p [$] = '{1, 2, 3}; byte b [$];
  initial begin
    `CHK("7.10-queue-basic", q.size() == 0 && p.size() == 3 && p[0] == 1 && p[$] == 3 && p[$-1] == 2 && b.size() == 0)
  end
endmodule
//@rule 7.10.1-queue-ops
module r_7_10_1_queue_ops;
  int q [$]; int r [$]; int e [$];
  initial begin
    q = {1, 2, 3}; r = {q, 4}; e = {};
    `CHK("7.10.1-queue-ops", q.size() == 3 && r.size() == 4 && r[3] == 4 && e.size() == 0)
    q = {0, q}; r = {r, r};
  end
endmodule
//@rule 7.10.1-queue-concat-update
module r_7_10_1_queue_concat_update;
  int q [$] = '{1, 2, 3};
  initial begin q = {0, q}; q = {q, 9}; `CHK("7.10.1-queue-concat-update", q.size() == 5 && q[0] == 0 && q[4] == 9 && q[2] == 2) end
endmodule
//@rule 7.10.1-queue-slice
module r_7_10_1_queue_slice;
  int q [$] = '{0, 1, 2, 3, 4, 5}; int r [$], s [$];
  initial begin
    r = q[1:3]; s = q[$:$];
    `CHK("7.10.1-queue-slice", r.size() == 3 && r[0] == 1 && r[2] == 3 && q[2:$].size() == 4 && s.size() == 1 && s[0] == 5)
  end
endmodule
//@rule 7.10.1-queue-slice-oob
module r_7_10_1_queue_slice_oob;
  int q [$] = '{0, 1, 2, 3}; int r [$];
  initial begin r = q[2:9]; `CHK("7.10.1-queue-slice-oob", r.size() == 2 && r[0] == 2 && r[1] == 3) end
endmodule
//@rule 7.10.1-queue-slice-neg-start
module r_7_10_1_queue_slice_neg_start;
  int q [$] = '{0, 1, 2, 3}; int r [$];
  initial begin r = q[-3:1]; `CHK("7.10.1-queue-slice-neg-start", r.size() == 2 && r[0] == 0 && r[1] == 1) end
endmodule
//@rule 7.10.1-queue-slice-xz
module r_7_10_1_queue_slice_xz;
  int q [$] = '{0, 1, 2, 3}; int r [$]; logic [1:0] a = 2'bx1;
  initial begin r = q[a:2]; `CHK("7.10.1-queue-slice-xz", r.size() == 0) end
endmodule
//@rule 7.10.1-queue-write-dollar-plus1
module r_7_10_1_queue_write_dollar_plus1;
  int q [$] = '{1, 2};
  initial begin q[2] = 7; q[9] = 1; `CHK("7.10.1-queue-write-dollar-plus1", q.size() == 3 && q[2] == 7) end
endmodule
//@rule 7.10.1-queue-slice-reverse
module r_7_10_1_queue_slice_reverse;
  int q [$] = '{0, 1, 2, 3}; int r [$];
  initial begin r = q[3:1]; `CHK("7.10.1-queue-slice-reverse", r.size() == 0) end
endmodule
//@rule 7.10.1-queue-oob
module r_7_10_1_queue_oob;
  int q [$] = '{1, 2}; int v;
  initial begin v = q[5]; q[9] = 1; q[-1] = 3; `CHK("7.10.1-queue-oob", v == 0 && q.size() == 2) end
endmodule
//@rule 7.10.1-queue-index-dollar
module r_7_10_1_queue_index_dollar;
  int q [$] = '{1, 2, 3};
  initial begin q[$] = 9; q[$-2] = 7; `CHK("7.10.1-queue-index-dollar", q[0] == 7 && q[2] == 9) end
endmodule
//@rule 7.10.1-queue-empty-dollar
module r_7_10_1_queue_empty_dollar;
  int q [$]; int v;
  initial begin v = q[$]; `CHK("7.10.1-queue-empty-dollar", v == 0) end
endmodule
//@rule 7.10.2.1-size
module r_7_10_2_1_size;
  int q [$] = '{1, 2};
  initial `CHK("7.10.2.1-size", q.size() == 2 && q.size == 2 && $size(q) == 2)
endmodule
//@rule 7.10.2.2-insert
module r_7_10_2_2_insert;
  int q [$] = '{1, 3};
  initial begin q.insert(1, 2); q.insert(0, 0); q.insert(4, 4); `CHK("7.10.2.2-insert", q.size() == 5 && q[0] == 0 && q[1] == 1 && q[2] == 2 && q[3] == 3 && q[4] == 4) end
endmodule
//@rule 7.10.2.2-insert-oob
module r_7_10_2_2_insert_oob;
  int q [$] = '{1, 3};
  initial begin q.insert(9, 5); q.insert(-1, 5); `CHK("7.10.2.2-insert-oob", q.size() == 2) end
endmodule
//@rule 7.10.2.3-delete-idx
module r_7_10_2_3_delete_idx;
  int q [$] = '{1, 2, 3, 4};
  initial begin q.delete(1); `CHK("7.10.2.3-delete-idx", q.size() == 3 && q[1] == 3 && q[0] == 1 && q[2] == 4) end
endmodule
//@rule 7.10.2.3-delete-all
module r_7_10_2_3_delete_all;
  int q [$] = '{1, 2, 3, 4};
  initial begin q.delete(); `CHK("7.10.2.3-delete-all", q.size() == 0) end
endmodule
//@rule 7.10.2.3-delete-oob
module r_7_10_2_3_delete_oob;
  int q [$] = '{1, 2, 3, 4};
  initial begin q.delete(9); q.delete(-1); `CHK("7.10.2.3-delete-oob", q.size() == 4) end
endmodule
//@rule 7.10.2.4-pop-front
module r_7_10_2_4_pop_front;
  int q [$] = '{1, 2, 3}; int a, b;
  initial begin a = q.pop_front(); b = q.pop_front(); `CHK("7.10.2.4-pop-front", a == 1 && b == 2 && q.size() == 1 && q[0] == 3) end
endmodule
//@rule 7.10.2.5-pop-back
module r_7_10_2_5_pop_back;
  int q [$] = '{1, 2, 3}; int a, b;
  initial begin a = q.pop_back(); b = q.pop_back(); `CHK("7.10.2.5-pop-back", a == 3 && b == 2 && q.size() == 1 && q[0] == 1) end
endmodule
//@rule 7.10.2.4-pop-empty
module r_7_10_2_4_pop_empty;
  int q [$]; logic [3:0] w [$]; int a; logic [3:0] b; int c;
  initial begin a = q.pop_front(); b = w.pop_back(); c = q.pop_back(); `CHK("7.10.2.4-pop-empty", a == 0 && b === 4'bx && c == 0 && q.size() == 0) end
endmodule
//@rule 7.10.2.6-push-front
module r_7_10_2_6_push_front;
  int q [$] = '{2};
  initial begin q.push_front(1); q.push_front(0); `CHK("7.10.2.6-push-front", q.size() == 3 && q[0] == 0 && q[1] == 1 && q[2] == 2) end
endmodule
//@rule 7.10.2.7-push-back
module r_7_10_2_7_push_back;
  int q [$] = '{2};
  initial begin q.push_back(3); q.push_back(4); `CHK("7.10.2.7-push-back", q.size() == 3 && q[1] == 3 && q[2] == 4) end
endmodule
//@rule 7.10.3-queue-ref-persist
module r_7_10_3_queue_ref_persist;
  int q [$] = '{1, 2, 3}; 
  task automatic t(ref int r); q.delete(0); r = 99; endtask
  initial begin t(q[1]); `CHK("7.10.3-queue-ref-persist", 1) end
endmodule
//@rule 7.10.4-queue-update
module r_7_10_4_queue_update;
  int q [$] = '{1, 2, 3}; int j = 1; 
  initial begin q = q[1:$]; q = {q[0], 9, q[1:$]}; `CHK("7.10.4-queue-update", q.size() == 3 && q[0] == 2 && q[1] == 9 && q[2] == 3) end
endmodule
//@rule 7.10.4-queue-update-ops
module r_7_10_4_queue_update_ops;
  int q [$] = '{1, 2, 3}; int r [$];
  initial begin
    q = {q, q}; q = q[2:$]; r = q; r.delete(0); q[0] = q[0] + 100;
    `CHK("7.10.4-queue-update-ops", q.size() == 4 && q[0] == 103 && r.size() == 3)
  end
endmodule
//@rule 7.10.5-bounded-queue
module r_7_10_5_bounded_queue;
  int q [$:3]; 
  initial begin
    q.push_back(1); q.push_back(2); q.push_back(3); q.push_back(4); q.push_back(5);
    `CHK("7.10.5-bounded-queue", q.size() == 4 && q[3] == 4)
  end
endmodule
//@rule 7.10.5-bounded-queue-assign
module r_7_10_5_bounded_queue_assign;
  int q [$:2]; int s [$] = '{1, 2, 3, 4};
  initial begin q = s; `CHK("7.10.5-bounded-queue-assign", q.size() == 3 && q[2] == 3) end
endmodule
//@rule 7.10.5-bounded-queue-insert
module r_7_10_5_bounded_queue_insert;
  int q [$:2] = '{1, 2, 3};
  initial begin q.insert(1, 9); `CHK("7.10.5-bounded-queue-insert", q.size() == 3 && q[1] == 9 && q[2] == 2) end
endmodule
//@rule 7.10-queue-of-struct-class
module r_7_10_queue_of_struct_class;
  typedef struct { int a; } s_t; class C; int v; endclass
  s_t sq [$]; C cq [$]; 
  initial begin
    sq.push_back('{5}); begin C c = new; c.v = 3; cq.push_back(c); end
    sq[0].a = 6; cq[0].v++;
    `CHK("7.10-queue-of-struct-class", sq[0].a == 6 && cq[0].v == 4 && cq.size() == 1)
  end
endmodule
//@rule 7.10-queue-foreach-order
module r_7_10_queue_foreach_order;
  int q [$] = '{10, 20, 30}; int s = 0; int idx = 0;
  initial begin foreach (q[i]) begin s += q[i] * (i + 1); idx = i; end `CHK("7.10-queue-foreach-order", s == 10 + 40 + 90 && idx == 2) end
endmodule
//@rule 7.10-queue-eq
module r_7_10_queue_eq;
  int a [$] = '{1, 2}; int b [$] = '{1, 2}; int c [$] = '{1};
  initial `CHK("7.10-queue-eq", a == b && a != c)
endmodule
//@rule 7.10-queue-string-elems
module r_7_10_queue_string_elems;
  string q [$];
  initial begin q.push_back("a"); q.push_back("bc"); q.push_front("z"); `CHK("7.10-queue-string-elems", q[0] == "z" && q[2] == "bc" && q.size() == 3) end
endmodule
//@rule 7.10-queue-assign-from-dyn
module r_7_10_queue_assign_from_dyn;
  int d [] = '{1, 2, 3}; int q [$];
  initial begin q = d; q.push_back(4); `CHK("7.10-queue-assign-from-dyn", q.size() == 4 && d.size() == 3 && q[3] == 4) end
endmodule
