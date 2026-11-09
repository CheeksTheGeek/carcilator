// Engine parity: variables written from tasks and functions, signed/unsigned arithmetic and an
// integer, timescale with a coarse unit.
`timescale 100ns/10ns
module top;
  integer i;
  reg signed [7:0] s;
  reg [15:0] u;
  real r;
  realtime rt;
  time t;
  task bump(input integer n); begin i = i + n; s = s - n; u = u << 1; end endtask
  function real half(input real x); half = x / 2.0; endfunction
  initial begin
    $dumpfile("d_tasks.vcd");
    i = 0; s = 0; u = 16'h0001; r = 10.0; rt = 0.5; t = 0;
    $dumpvars(0, top);
    repeat (5) begin
      #2.5 bump(3);
      r = half(r);
      rt = rt + $realtime;
      t = $time;
    end
    $finish;
  end
endmodule
