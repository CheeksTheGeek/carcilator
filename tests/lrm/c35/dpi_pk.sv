`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  typedef struct packed {bit [7:0] a; bit [7:0] b;} p_t;
  import "DPI-C" function int c_pk(input p_t p);
  import "DPI-C" function int c_pk4(input logic [15:0] p);
  import "DPI-C" task c_tsk(input int d, output int r);
  import "DPI-C" pure function int c_pure(input int x);
  import "DPI-C" function int c_bits(input bit [39:0] v, input int i);
  p_t pv = 16'h1234; int r; logic [15:0] l4 = 16'h00ff;
  initial begin
    `CHK("35.5.packed-struct-arg", c_pk(pv) == 16'h1234)
    `CHK("35.5.packed-logic-arg", c_pk4(l4) == 16'h00ff)
    c_tsk(5, r);
    `CHK("35.5.import-task", r == 50)
    `CHK("35.6.pure-function", c_pure(6) == 7)
    `CHK("35.5.svdpi-bitsel", c_bits(40'h8000000001, 0) == 1 && c_bits(40'h8000000001, 39) == 1 && c_bits(40'h8000000001, 20) == 0)
    $finish;
  end
endmodule
