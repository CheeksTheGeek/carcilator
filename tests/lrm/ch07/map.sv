`include "chk.svh"
//@rule 7.12.5-array-map
module r_7_12_5_array_map;
  int A[] = {1, 2, 3}, B[] = {2, 3, 5}, C[$]; bit Compare[];
  initial begin
    A = A.map() with (item + 1);
    C = A.map(a) with (a + B[a.index]);
    Compare = A.map(a) with (a == B[a.index]);
    `CHK("7.12.5-array-map", A.size() == 3 && A[0] == 2 && A[2] == 4 && C.size() == 3 && C[0] == 4 && C[1] == 6 && C[2] == 9 && Compare.size() == 3 && Compare[0] == 1 && Compare[1] == 1 && Compare[2] == 0)
  end
endmodule
