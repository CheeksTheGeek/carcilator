`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  import "DPI-C" function void c_open(input int a [], output int sum);
  int arr[4] = '{1, 2, 3, 4}; int dyn[]; int sum;
  initial begin
    c_open(arr, sum);
    `CHK("35.5.open-array-fixed", sum == 10)
    dyn = new[3]; dyn[0] = 10; dyn[1] = 20; dyn[2] = 30;
    c_open(dyn, sum);
    `CHK("35.5.open-array-dyn", sum == 60)
    $finish;
  end
endmodule
