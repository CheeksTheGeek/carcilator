// A nested `default:` of an assignment pattern over a multi-dimensional array fills the scalar
// leaves with the value, not with the bit-level pattern slang folds it into
// (t_array_pattern_default_recursive).
module t;
  int a[2][3];
  int m[2][3];
  int z = 2;
  int b[2][3];
  initial begin
    a = '{default: '{default: 7}};
    m = '{0: '{0: 1, default: 3}, default: '{default: 2}};
    b = '{default: '{default: z}};
    if (a[1][2] == 7 && a[0][0] == 7 && m[0][0] == 1 && m[0][2] == 3 && m[1][0] == 2
        && m[1][2] == 2 && b[1][1] == 2) $write("PASS\n");
    else $write("FAIL %0d %0d %0d\n", a[1][2], m[1][0], b[1][1]);
    $finish;
  end
endmodule
