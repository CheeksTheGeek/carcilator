`include "chk.svh"
// 13.5.2: a ref to an element of a queue, dynamic array or associative array follows the element while it
// exists; once the element is gone the reference keeps working on its own storage.
//@rule 13.5.2-ref-assoc-elem-outdated-delete
module r_13_5_2_ref_assoc_elem_outdated_delete;
  int a[string]; int seen = -1;
  task automatic t(ref int r); r = 4; #2 r = 99; seen = r; endtask
  initial begin
    a["k"] = 0; a["j"] = 1;
    fork t(a["k"]); begin #1 a.delete("k"); end join
    `CHK("13.5.2-ref-assoc-elem-outdated-delete", a.size() == 1 && !a.exists("k") && a["j"] == 1 && seen == 99)
  end
endmodule
//@rule 13.5.2-ref-queue-elem-pop-front
module r_13_5_2_ref_queue_elem_pop_front;
  int q[$] = '{1, 2, 3}; int seen = -1, popped = -1;
  task automatic t(ref int r); r = 20; #2 r += 1; seen = r; endtask
  initial begin
    fork t(q[0]); begin #1 popped = q.pop_front(); end join
    `CHK("13.5.2-ref-queue-elem-pop-front", popped == 20 && seen == 21 && q.size() == 2 && q[0] == 2 && q[1] == 3)
  end
endmodule
//@rule 13.5.2-ref-queue-elem-two-refs
module r_13_5_2_ref_queue_elem_two_refs;
  int q[$] = '{1, 2, 3};
  task automatic t(ref int r, input int d); #d r += 10; endtask
  initial begin
    fork t(q[1], 1); t(q[1], 2); join
    `CHK("13.5.2-ref-queue-elem-two-refs", q[1] == 22 && q.size() == 3)
  end
endmodule
//@rule 13.5.2-ref-queue-elem-seen-by-methods
module r_13_5_2_ref_queue_elem_seen_by_methods;
  int q[$] = '{1, 2, 3}; int sum = -1, mx = -1; int f[$];
  task automatic t(ref int r); r = 10; #2 r = 20; endtask
  initial begin
    fork t(q[1]); begin #1 sum = q.sum(); mx = q.max()[0]; f = q.find(x) with (x > 5); end join
    `CHK("13.5.2-ref-queue-elem-seen-by-methods", sum == 14 && mx == 10 && f.size() == 1 && f[0] == 10 && q[1] == 20)
  end
endmodule
//@rule 13.5.2-ref-queue-elem-plain-after-call
module r_13_5_2_ref_queue_elem_plain_after_call;
  int q[$] = '{1, 2, 3}; int q2[$];
  task automatic t(ref int r); r = 10; endtask
  initial begin
    t(q[1]); q2 = q; q2[1] = 5;
    `CHK("13.5.2-ref-queue-elem-plain-after-call", q[1] == 10 && q2[1] == 5 && q.size() == 3 && q[0] == 1 && q[2] == 3)
  end
endmodule
//@rule 13.5.2-ref-queue-elem-sequential-calls
module r_13_5_2_ref_queue_elem_sequential_calls;
  int q[$] = '{1, 2, 3};
  function automatic void inc(ref int r); r++; endfunction
  initial begin
    for (int i = 0; i < 3; i++) inc(q[i]);
    inc(q[1]); q.push_back(7); inc(q[3]);
    `CHK("13.5.2-ref-queue-elem-sequential-calls", q.size() == 4 && q[0] == 2 && q[1] == 4 && q[2] == 4 && q[3] == 8)
  end
endmodule
//@rule 13.5.2-ref-queue-elem-of-queues
module r_13_5_2_ref_queue_elem_of_queues;
  int qq[$][$]; int seen = -1;
  task automatic t(ref int r[$]); r.push_back(9); #2 r.push_back(8); seen = r.size(); endtask
  initial begin
    qq = '{'{1}, '{2, 3}};
    fork t(qq[1]); begin #1 qq.push_front('{0}); end join
    `CHK("13.5.2-ref-queue-elem-of-queues", seen == 4 && qq.size() == 3 && qq[2].size() == 4 && qq[2][3] == 8)
  end
endmodule
//@rule 13.5.2-ref-dyn-elem-live
module r_13_5_2_ref_dyn_elem_live;
  int d[] = new[3]; int mid = -1;
  task automatic t(ref int r); r = 3; #2 r += 1; endtask
  initial begin
    fork t(d[2]); begin #1 mid = d[2]; end join
    `CHK("13.5.2-ref-dyn-elem-live", mid == 3 && d[2] == 4)
  end
endmodule
