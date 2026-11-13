// LRM 18.5.8 / 7.5 / 7.10: randomization of multi-dimensional dynamic containers
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE dd_elems
module t;
  class C; rand int dd[][];
    constraint c { dd[0][0] == 10; dd[1][0] inside {20, 30, 40}; dd[1][1] > 50; dd[0][1] < 100; }
    function new(); dd = new[2]; dd[0] = new[3]; dd[1] = new[4]; endfunction endclass
  C o = new; int ok = 1; int shape = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!o.randomize()) ok = 0;
      else if (!(o.dd[0][0] == 10 && (o.dd[1][0] inside {20, 30, 40}) && o.dd[1][1] > 50 && o.dd[0][1] < 100)) ok = 0;
      if (o.dd.size() != 2 || o.dd[0].size() != 3 || o.dd[1].size() != 4) shape = 0;
    end
    chk("dd.element-constraints", ok); chk("dd.shape-kept", shape); $finish;
  end
endmodule
//// PROBE dd_foreach2
module t;
  class C; rand int dd[][];
    constraint c { foreach (dd[i, j]) dd[i][j] == 10 * i + j; }
    function new(); dd = new[3]; dd[0] = new[1]; dd[1] = new[2]; dd[2] = new[4]; endfunction endclass
  C o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 5; n++) begin
      if (!o.randomize()) ok = 0;
      foreach (o.dd[i, j]) if (o.dd[i][j] != 10 * i + j) ok = 0;
    end
    chk("dd.foreach-two-vars", ok); $finish;
  end
endmodule
//// PROBE dd_sizes
module t;
  class C; rand int dd[][];
    constraint c { dd.size() inside {[2:4]}; foreach (dd[i]) { dd[i].size() == i + 2; foreach (dd[i][j]) dd[i][j] == i * 100 + j; } }
  endclass
  C o = new; int ok = 1; int seen2 = 0, seen3 = 0, seen4 = 0;
  initial begin
    for (int n = 0; n < 30; n++) begin
      if (!o.randomize()) ok = 0;
      else begin
        if (o.dd.size() < 2 || o.dd.size() > 4) ok = 0;
        foreach (o.dd[i]) begin
          if (o.dd[i].size() != i + 2) ok = 0;
          foreach (o.dd[i][j]) if (o.dd[i][j] != i * 100 + j) ok = 0;
        end
        if (o.dd.size() == 2) seen2 = 1; if (o.dd.size() == 3) seen3 = 1; if (o.dd.size() == 4) seen4 = 1;
      end
    end
    chk("dd.size-both-levels", ok); chk("dd.outer-size-varies", seen2 + seen3 + seen4 >= 2); $finish;
  end
endmodule
//// PROBE dd_rowsize_only
module t;
  class C; rand bit [7:0] dd[][];
    constraint c { dd.size() == 3; foreach (dd[i]) dd[i].size() inside {[1:5]}; dd[0].size() == 5; dd[1][0] > 200; }
  endclass
  C o = new; int ok = 1; int var2 = 0, var3 = 0;
  initial begin
    for (int n = 0; n < 30; n++) begin
      if (!o.randomize()) ok = 0;
      else begin
        if (o.dd.size() != 3 || o.dd[0].size() != 5 || o.dd[1].size() < 1 || o.dd[1].size() > 5 || o.dd[2].size() < 1 || o.dd[2].size() > 5) ok = 0;
        if (o.dd[1][0] <= 200) ok = 0;
        if (o.dd[1].size() != 1) var2 = 1; if (o.dd[2].size() != 1) var3 = 1;
      end
    end
    chk("dd.row-size-ranges", ok); chk("dd.row-sizes-vary", var2 && var3); $finish;
  end
endmodule
//// PROBE dd_unsat
module t;
  class C; rand int dd[][]; constraint c { dd.size() == 2; dd[0].size() == 2; dd[0][0] > 5; dd[0][0] < 3; } endclass
  C o = new; int r;
  initial begin r = o.randomize(); chk("dd.unsat-returns-0", r == 0); $finish; end
endmodule
//// PROBE qq_foreach
module t;
  class C; rand int qq[$][$];
    constraint c { foreach (qq[i, j]) qq[i][j] == (2 * i) + j; }
    function new(); qq = '{ '{1, 2}, '{3, 4, 5}, '{6}}; endfunction endclass
  C o = new; int ok = 1; int shape = 1;
  initial begin
    for (int n = 0; n < 5; n++) begin
      if (!o.randomize()) ok = 0;
      foreach (o.qq[i, j]) if (o.qq[i][j] != 2 * i + j) ok = 0;
      if (o.qq.size() != 3 || o.qq[0].size() != 2 || o.qq[1].size() != 3 || o.qq[2].size() != 1) shape = 0;
    end
    chk("qq.foreach-values", ok); chk("qq.shape-kept", shape); $finish;
  end
endmodule
//// PROBE qq_sizes
module t;
  class C; rand bit [3:0] qq[$][$];
    constraint c { qq.size() == 3; foreach (qq[i]) qq[i].size() == i + 1; foreach (qq[i, j]) qq[i][j] > 10; }
  endclass
  C o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 10; n++) begin
      if (!o.randomize()) ok = 0;
      else begin
        if (o.qq.size() != 3) ok = 0;
        foreach (o.qq[i]) begin
          if (o.qq[i].size() != i + 1) ok = 0;
          foreach (o.qq[i][j]) if (o.qq[i][j] <= 10) ok = 0;
        end
      end
    end
    chk("qq.sizes-and-elements", ok); $finish;
  end
endmodule
//// PROBE mixed_shapes
module t;
  class C;
    rand int queue_dyn[$][]; rand int dyn_queue[][$]; rand int queue_unp[$][3]; rand int unp_queue[3][$]; rand int dyn_unp[][2];
    constraint c {
      foreach (queue_dyn[i, j]) queue_dyn[i][j] == i + j + 3;
      foreach (dyn_queue[i, j]) dyn_queue[i][j] == 3 * i + j + 2;
      foreach (unp_queue[i, j]) unp_queue[i][j] == i * 5 + j + 1;
      foreach (queue_unp[i, j]) queue_unp[i][j] == 100 + i * 10 + j;
      foreach (dyn_unp[i, j]) dyn_unp[i][j] == 200 + i * 10 + j;
    }
    function new();
      queue_dyn = {}; queue_dyn[0] = new[3]; queue_dyn[1] = new[4];
      dyn_queue = new[2]; dyn_queue[0] = {7, 8, 9}; dyn_queue[1] = {10};
      queue_unp = {}; queue_unp.push_back('{0, 0, 0}); queue_unp.push_back('{0, 0, 0});
      unp_queue[0] = {17, 18}; unp_queue[1] = {19}; unp_queue[2] = {20};
      dyn_unp = new[2];
    endfunction endclass
  C o = new; int ok = 1; int shape = 1;
  initial begin
    for (int n = 0; n < 3; n++) begin
      if (!o.randomize()) ok = 0;
      foreach (o.queue_dyn[i, j]) if (o.queue_dyn[i][j] != i + j + 3) ok = 0;
      foreach (o.dyn_queue[i, j]) if (o.dyn_queue[i][j] != 3 * i + j + 2) ok = 0;
      foreach (o.unp_queue[i, j]) if (o.unp_queue[i][j] != i * 5 + j + 1) ok = 0;
      foreach (o.queue_unp[i, j]) if (o.queue_unp[i][j] != 100 + i * 10 + j) ok = 0;
      foreach (o.dyn_unp[i, j]) if (o.dyn_unp[i][j] != 200 + i * 10 + j) ok = 0;
      if (o.queue_dyn.size() != 2 || o.queue_dyn[0].size() != 3 || o.queue_dyn[1].size() != 4) shape = 0;
      if (o.dyn_queue.size() != 2 || o.dyn_queue[0].size() != 3 || o.dyn_queue[1].size() != 1) shape = 0;
      if (o.unp_queue[0].size() != 2 || o.unp_queue[1].size() != 1 || o.unp_queue[2].size() != 1) shape = 0;
      if (o.queue_unp.size() != 2 || o.dyn_unp.size() != 2) shape = 0;
    end
    chk("mixed.foreach-values", ok); chk("mixed.shape-kept", shape); $finish;
  end
endmodule
//// PROBE fixed_inner_size_fixed
module t;
  class C; rand int dq[][3]; constraint c { dq.size() == 4; foreach (dq[i, j]) dq[i][j] == i - j; } endclass
  C o = new; int ok = 1;
  initial begin
    if (!o.randomize()) ok = 0;
    else begin
      if (o.dq.size() != 4) ok = 0;
      foreach (o.dq[i, j]) if (o.dq[i][j] != i - j) ok = 0;
    end
    chk("dq.fixed-rows-dynamic-outer", ok); $finish;
  end
endmodule
//// PROBE row_foreach_form
module t;
  class C; rand int dd[][];
    constraint c { dd.size() == 2; foreach (dd[i]) dd[i].size() == 2 + i; foreach (dd[i]) foreach (dd[i][j]) dd[i][j] == 7 * i + j; dd[1][2] == 9; }
  endclass
  C o = new; int ok = 1;
  initial begin
    if (!o.randomize()) ok = 0;
    else begin
      if (o.dd[0].size() != 2 || o.dd[1].size() != 3) ok = 0;
      foreach (o.dd[i, j]) if (o.dd[i][j] != 7 * i + j) ok = 0;
    end
    chk("dd.nested-foreach-form", ok); $finish;
  end
endmodule
