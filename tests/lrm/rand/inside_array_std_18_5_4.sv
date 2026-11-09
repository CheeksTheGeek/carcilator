// LRM 18.5.4 / 11.4.13: `inside` over the elements of an array in a constraint, and
// std::randomize (18.12) of fixed-size arrays with a unique constraint.
module t;
  int q[$] = '{12, 13, 17, 19};
  int dyn[] = '{21, 22, 23};
  int fixed_set[3] = '{5, 6, 7};
  int x, ok;
  int arr[6];
  int mat[2][3];
  initial begin
    int bad = 0;
    repeat (40) begin
      ok = std::randomize(x) with { x inside {q}; };
      if (ok != 1 || !(x == 12 || x == 13 || x == 17 || x == 19)) bad++;
      ok = std::randomize(x) with { x inside {dyn, 100}; };
      if (ok != 1 || !(x == 21 || x == 22 || x == 23 || x == 100)) bad++;
      ok = std::randomize(x) with { x inside {fixed_set}; };
      if (ok != 1 || !(x >= 5 && x <= 7)) bad++;
      ok = std::randomize(arr) with { unique {arr}; foreach (arr[i]) arr[i] inside {[1:6]}; };
      if (ok != 1) bad++;
      else foreach (arr[i]) begin
        if (arr[i] < 1 || arr[i] > 6) bad++;
        foreach (arr[j]) if (i != j && arr[i] == arr[j]) bad++;
      end
      ok = std::randomize(mat) with { foreach (mat[i, j]) mat[i][j] == i * 10 + j; };
      if (ok != 1 || mat[0][0] != 0 || mat[1][2] != 12 || mat[1][0] != 10) bad++;
    end
    if (bad == 0) $display("PASS 18.5.4-inside-array"); else $display("FAIL 18.5.4-inside-array bad=%0d", bad);
    $finish;
  end
endmodule
