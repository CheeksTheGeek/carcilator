`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  typedef struct {int a; int b;} u_t;
  import "DPI-C" function int c_us(input u_t s);
  import "DPI-C" function void c_us_out(output u_t s);
  import "DPI-C" function int c_fixed(input int a [3]);
  u_t uv = '{3, 4}; u_t uo; int arr[3] = '{5, 6, 7};
  initial begin
    `CHK("35.5.unpacked-struct-arg", c_us(uv) == 34)
    c_us_out(uo);
    `CHK("35.5.unpacked-struct-output", uo.a == 11 && uo.b == 22)
    `CHK("35.5.fixed-array-arg", c_fixed(arr) == 18)
    $finish;
  end
endmodule
