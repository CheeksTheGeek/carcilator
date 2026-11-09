`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  typedef struct packed {logic [3:0] a; logic [7:0] b;} ps_t;
  typedef enum logic [2:0] {A, B} e_t;
  logic [7:0] v; int arr [3:0][1:2]; logic [3:0][7:0] pk [2];
  int dyn []; int q [$]; int aa [string];
  typedef bit node; node [2:0] nx; int signed ys; typedef struct {node A,B;} AB_t; AB_t AB[10]; enum {EA,EB,EC=99} anon_e;
  string tn;
  initial begin
    dyn = new[5]; q = {1,2,3};
    `CHK("20.6.bits-vec", $bits(v) == 8)
    `CHK("20.6.bits-type", $bits(ps_t) == 12)
    `CHK("20.6.bits-int", $bits(int) == 32)
    `CHK("20.6.bits-expr-no-eval", $bits(v + 9'd0) == 9)
    `CHK("20.6.bits-fixed-unpacked", $bits(arr) == 32*8)
    `CHK("20.6.bits-dyn", $bits(dyn) == 5*32)
    `CHK("20.6.bits-queue", $bits(q) == 3*32)
    `CHK("20.6.bits-enum", $bits(e_t) == 3)
    `CHK("20.6.bits-string-lit", $bits("abc") == 24)
    `CHK("20.6.isunbounded-param", $isunbounded($) == 1)
    `CHK("20.6.isunbounded-0", $isunbounded(3) == 0)
    tn = $typename(nx);
    `CHK("20.6.typename-typedef-resolved", tn == "bit [2:0]" || tn == "bit[2:0]")
    `CHK("20.6.typename-signing-removed", $typename(ys) == "int")
    `CHK("20.6.typename-int", $typename(int) == "int")
    `CHK("20.6.typename-real", $typename(real) == "real")
    `CHK("20.6.typename-string", $typename(string) == "string")
    `CHK("20.6.typename-struct-array", $typename(AB) == "struct{bit A;bit B;}t.AB_t$[0:9]")
    tn = $typename(anon_e);
    `CHK("20.6.typename-enum-values", tn.substr(0, 38) == "enum{EA=32'sd0,EB=32'sd1,EC=32'sd99}t.e")
    `CHK("20.6.typename-dyn-array", $typename(dyn) == "int$[]")
    `CHK("20.6.typename-queue", $typename(q) == "int$[$]")
    `CHK("20.6.typename-assoc", $typename(aa) == "int$[string]")
    `CHK("20.6.typename-unsized-range", $typename(arr) == "int$[3:0][1:2]")
    // 20.7 array queries
    `CHK("20.7.dimensions-vec", $dimensions(v) == 1)
    `CHK("20.7.dimensions-mixed", $dimensions(pk) == 3)
    `CHK("20.7.dimensions-scalar", $dimensions(int) == 1)
    `CHK("20.7.dimensions-dyn", $dimensions(dyn) == 2)
    `CHK("20.7.unpacked_dimensions", $unpacked_dimensions(pk) == 1 && $unpacked_dimensions(arr) == 2 && $unpacked_dimensions(v) == 0)
    `CHK("20.7.left-desc", $left(arr, 1) == 3 && $right(arr, 1) == 0)
    `CHK("20.7.left-asc", $left(arr, 2) == 1 && $right(arr, 2) == 2)
    `CHK("20.7.low-high", $low(arr, 1) == 0 && $high(arr, 1) == 3 && $low(arr, 2) == 1 && $high(arr, 2) == 2)
    `CHK("20.7.increment", $increment(arr, 1) == 1 && $increment(arr, 2) == -1)
    `CHK("20.7.size", $size(arr, 1) == 4 && $size(arr, 2) == 2 && $size(arr) == 4)
    `CHK("20.7.size-dyn", $size(dyn) == 5)
    `CHK("20.7.size-queue", $size(q) == 3)
    `CHK("20.7.dim-order-packed-after-unpacked", $size(pk, 1) == 2 && $size(pk, 2) == 4 && $size(pk, 3) == 8)
    `CHK("20.7.dim-default-1", $left(v) == 7 && $right(v) == 0 && $low(v) == 0 && $high(v) == 7)
    `CHK("20.7.size-on-type", $size(ps_t) == 12)
    `CHK("20.7.low-queue", $low(q) == 0 && $high(q) == 2 && $left(q) == 0 && $right(q) == 2)
    `CHK("20.7.size-empty-dyn", $size(int'(0)) == 32)
    $finish;
  end
endmodule
