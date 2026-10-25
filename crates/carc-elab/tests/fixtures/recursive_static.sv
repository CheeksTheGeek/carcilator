// A recursive subroutine that cannot suspend gets one copy of its arguments per call, as in
// Verilator (the LRM's static storage would make `x` shared between the levels).
module t;
  task factorial1(input [31:0] x, output [31:0] out);
    if (x >= 2) begin
      factorial1(x - 1, out);
      out = out * x;
    end
    else out = 1;
  endtask

  function int factorial2(input int x);
    if (x >= 2) factorial2 = factorial2(x - 1) * x;
    else factorial2 = 1;
  endfunction

  int result;
  initial begin
    factorial1(5, result);
    $display("f1=%0d f2=%0d", result, factorial2(6));
    $finish;
  end
endmodule
