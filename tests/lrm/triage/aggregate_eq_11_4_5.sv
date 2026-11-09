// LRM 11.4.5: equality operators on unpacked arrays of equal type compare element by element (multi-dimensional too).
module t;
  int a[2][2] = '{'{1,2},'{3,4}};
  int b[2][2] = '{'{1,2},'{3,4}};
  int c[2][2] = '{'{1,2},'{3,5}};
  initial begin
    if (a == b) $display("PASS 11.4.5-array2d-eq"); else $display("FAIL 11.4.5-array2d-eq");
    if (a != c) $display("PASS 11.4.5-array2d-ne"); else $display("FAIL 11.4.5-array2d-ne");
    $finish;
  end
endmodule
