// Original test (not derived from Verilator's): scalar integer, bit and real arguments.
module t;
  import "DPI-C" pure function byte  f_byte(input byte a);
  import "DPI-C" pure function shortint f_short(input shortint a);
  import "DPI-C" pure function int f_int(input int a, input int b);
  import "DPI-C" pure function longint f_long(input longint a);
  import "DPI-C" pure function bit f_bit(input bit a, input bit b);
  import "DPI-C" pure function real f_real(input real a);
  import "DPI-C" pure function shortreal f_sreal(input shortreal a);
  import "DPI-C" function int f_unsigned(input int unsigned a);
  initial begin
    $display("byte %0d", f_byte(-5));
    $display("short %0d", f_short(-300));
    $display("int %0d", f_int(40, 2));
    $display("long %0d", f_long(64'sh1_0000_0000));
    $display("bit %0d", f_bit(1, 0));
    $display("real %f", f_real(1.5));
    $display("sreal %f", f_sreal(2.25));
    $display("unsigned %0d", f_unsigned(32'hffff_fff0));
    $finish;
  end
endmodule
