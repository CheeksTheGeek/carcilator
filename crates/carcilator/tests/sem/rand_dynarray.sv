// Randomization of dynamic arrays and queues (IEEE 1800-2023 18.4, 18.5.8): the size is random when
// a constraint speaks of it, `foreach` and `unique` over the elements, `sum()`, an unconstrained
// array keeps its length, an enum array takes only enum values, rand_mode(0) freezes the array.
typedef enum bit [1:0] {A = 1, B = 3} e_t;

class D;
  rand bit [7:0] data[];
  rand int q[$];
  rand e_t modes[];
  rand bit [7:0] fixed_len[];
  rand bit [3:0] n;
  constraint c1 { data.size() inside {[3:6]}; foreach (data[i]) data[i] > i * 10; unique {data}; }
  constraint c2 { q.size() == 4; foreach (q[i]) q[i] inside {[1:5]}; q.sum() == 12; n == data.size(); }
  constraint c3 { modes.size() == 3; }
endclass

module t;
  D d;
  int ok, bad;
  initial begin
    d = new;
    d.fixed_len = new[5];
    for (int r = 0; r < 100; r++) begin
      ok = d.randomize();
      if (ok != 1) bad++;
      if (d.data.size() < 3 || d.data.size() > 6) begin bad++; $display("data size %0d", d.data.size()); end
      if (d.q.size() != 4 || d.n != d.data.size()) begin bad++; $display("q size or n"); end
      foreach (d.data[i]) if (d.data[i] <= i * 10) begin bad++; $display("element %0d", i); end
      foreach (d.data[i]) foreach (d.data[j]) if (i != j && d.data[i] == d.data[j]) bad++;
      if (d.q.sum() != 12) begin bad++; $display("sum %0d", d.q.sum()); end
      if (d.modes.size() != 3) bad++;
      foreach (d.modes[i]) if (d.modes[i] != A && d.modes[i] != B) begin bad++; $display("enum %0d", d.modes[i]); end
      if (d.fixed_len.size() != 5) begin bad++; $display("unconstrained size changed"); end
    end
    // elements of an unconstrained-size array are random
    begin
      bit seen_diff = 0;
      bit [7:0] first;
      // a declaration initializer of a static block variable runs before time 0 (IEEE 1800-2023
      // 6.21), when `d` is still null: the first sample is a statement
      first = d.fixed_len[0];
      for (int r = 0; r < 20; r++) begin void'(d.randomize()); if (d.fixed_len[0] != first) seen_diff = 1; end
      if (!seen_diff) begin bad++; $display("fixed_len elements never changed"); end
    end
    // std::randomize of a queue and of a dynamic array
    begin
      bit [7:0] sq[$];
      int unsigned da[];
      sq = '{0, 0, 0, 0};
      da = new[3];
      ok = std::randomize(sq) with { foreach (sq[j]) sq[j] > 10 && sq[j] < 100; };
      if (ok != 1 || sq.size() != 4) begin bad++; $display("std queue ok=%0d size=%0d", ok, sq.size()); end
      foreach (sq[j]) if (sq[j] <= 10 || sq[j] >= 100) begin bad++; $display("std queue element %0d", sq[j]); end
      ok = std::randomize(da) with { da.size() == 6; foreach (da[k]) da[k] inside {[1:50]}; };
      if (ok != 1 || da.size() != 6) begin bad++; $display("std array ok=%0d size=%0d", ok, da.size()); end
      foreach (da[k]) if (da[k] < 1 || da[k] > 50) begin bad++; $display("std array element %0d", da[k]); end
    end
    // rand_mode(0) freezes the contents
    d.data.rand_mode(0);
    begin
      bit [7:0] snap [];
      snap = d.data;
      void'(d.randomize() with { n inside {[0:15]}; });
      if (snap != d.data) begin bad++; $display("frozen array changed"); end
    end
    if (bad == 0) $display("PASS"); else $display("FAIL %0d", bad);
    $finish;
  end
endmodule
