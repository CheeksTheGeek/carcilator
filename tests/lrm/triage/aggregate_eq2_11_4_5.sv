// LRM 11.4.5: == and != (and === / !==) on unpacked structs, associative arrays, and arrays of equivalent but differently-indexed type.
module t;
  typedef struct { int a; string s; bit [3:0] v; } st_t;
  st_t x, y, z;
  int p[int], q[int], r[int];
  int u[1:0][2:0], w[0:1][0:2];
  initial begin
    x = '{1, "hi", 4'h3}; y = '{1, "hi", 4'h3}; z = '{1, "ho", 4'h3};
    if (x == y) $display("PASS 11.4.5-struct-eq"); else $display("FAIL 11.4.5-struct-eq");
    if (x != z) $display("PASS 11.4.5-struct-ne"); else $display("FAIL 11.4.5-struct-ne");
    if (x === y && x !== z) $display("PASS 11.4.5-struct-caseeq"); else $display("FAIL 11.4.5-struct-caseeq");
    p[1] = 10; p[2] = 20; q[2] = 20; q[1] = 10; r[1] = 10; r[2] = 21;
    if (p == q) $display("PASS 11.4.5-assoc-eq"); else $display("FAIL 11.4.5-assoc-eq");
    if (p != r) $display("PASS 11.4.5-assoc-ne"); else $display("FAIL 11.4.5-assoc-ne");
    foreach (u[i,j]) begin u[i][j] = i*3+j; end
    foreach (w[i,j]) begin w[i][j] = (1-i)*3+(2-j); end
    if (u == w) $display("PASS 11.4.5-array-equivalent-eq"); else $display("FAIL 11.4.5-array-equivalent-eq");
    $finish;
  end
endmodule
