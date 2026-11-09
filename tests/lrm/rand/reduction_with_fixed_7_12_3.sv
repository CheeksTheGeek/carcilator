// LRM 7.12.3 / 18.5.7.2: array reduction methods with a `with` clause (and item.index) in a constraint, over
// a fixed-size random array.
module t;
  class P;
    rand bit [3:0] array[4];
    rand int d[5];
    constraint c {
      array.product() with (item != 0 ? int'(item) : 1) <= 100;
      array.sum() with (int'(item != 0)) >= 2;
      d.sum() with (item.index * 2) == 20;
      d.sum() with (item) == 7;
      foreach (d[i]) d[i] inside {[0:5]};
    }
  endclass
  P p = new;
  initial begin
    int bad = 0;
    repeat (60) begin
      int prod = 1, nz = 0, s = 0;
      if (!p.randomize()) bad++;
      else begin
        foreach (p.array[i]) if (p.array[i] != 0) begin prod *= p.array[i]; nz++; end
        foreach (p.d[i]) s += p.d[i];
        if (prod > 100 || nz < 2 || s != 7) bad++;
      end
    end
    if (bad == 0) $display("PASS 7.12.3-fixed-array-reduction-with-index"); else $display("FAIL 7.12.3 bad=%0d", bad);
    $finish;
  end
endmodule
