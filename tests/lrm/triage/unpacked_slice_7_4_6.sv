// LRM 7.4.6 (the slice direction must match the declaration, so m is [7:0]): a slice of an unpacked array may be read and written with a range select.
module t;
  int m[7:0];
  initial begin
    foreach (m[i]) m[i] = i;
    m[7:1] = m[6:0];
    if (m[0] == 0 && m[1] == 0 && m[2] == 1 && m[7] == 6) $display("PASS 7.4.6-unpacked-slice"); else $display("FAIL 7.4.6-unpacked-slice");
    $finish;
  end
endmodule
