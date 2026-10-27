// A read with an out of range index into a middle dimension selects element 0
// (Verilator V3Unknown); a scalar read out of range is 0 (t_array_mda).
module t;
  int A[7][2];
  int S[3];
  int r = 0, s = 7;
  int idx = 7;
  initial begin
    for (int i = 0; i < 7; i++) for (int j = 0; j < 2; j++) A[i][j] = 10 * i + j + 1;
    S[0] = 5; S[1] = 6; S[2] = 7;
    r = A[idx][1];
    s = S[idx];
    if (r == 2 && s == 0) $write("PASS\n"); else $write("FAIL r=%0d s=%0d\n", r, s);
    $finish;
  end
endmodule
