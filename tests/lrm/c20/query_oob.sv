`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  int arr [3:0][1:2]; int d;
  initial begin
    d = 4;
    `CHK("20.7.dim-out-of-range-x", $isunknown($left(arr, d)))
    d = 0;
    `CHK("20.7.dim-0-x", $isunknown($size(arr, d)))
    d = 3;
    `CHK("20.7.dim-3-is-int-packed", $left(arr, d) == 31)
    $finish;
  end
endmodule
