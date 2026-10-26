// Original test: wide two-state vectors as input, output and inout.
module t;
  import "DPI-C" function int popc(input bit [99:0] v);
  import "DPI-C" function void rot(input bit [69:0] v, output bit [69:0] o);
  import "DPI-C" function void bump(inout bit [129:0] v);
  bit [69:0] r;
  bit [129:0] b;
  initial begin
    $display("popc %0d", popc(100'hf_0000_0000_0000_0000_0000_0001));
    rot(70'h20_0000_0000_0000_0001, r);
    $display("rot %h", r);
    b = 130'h3_ffff_ffff_ffff_ffff_ffff_ffff_ffff_ffff;
    bump(b);
    $display("bump %h", b);
    $finish;
  end
endmodule
