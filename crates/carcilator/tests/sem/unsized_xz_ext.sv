// An unsized literal whose top bit is X/Z extends with that bit (LRM 5.7.1), so it case-compares
// equal to the same literal sized to the full width (t_const).
module t;
  initial begin
    if (68'hx_xxxxxxxx_xxxxxxxx !== 'dX) $write("FAIL x\n");
    else if (68'hz_zzzzzzzz_zzzzzzzz !== 'dZ) $write("FAIL z\n");
    else if (68'bz !== 'bz) $write("FAIL bz\n");
    else $write("PASS\n");
    $finish;
  end
endmodule
