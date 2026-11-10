// A four-state variable the testbench writes (an event-driven unit) is a native two-plane field of the
// schedule, not an opaque cell: the combinational and clocked logic that reads it stays static, as with
// `--two-state`. `w` has a side effect on a path no enum value reaches (`$fatal` in the default arm), so
// its unit stays on the kernel in both models; before the fix every reader of `w`, and the writer of `f`,
// followed it there because `f` and `x` were opaque to the schedule.
package p;
  typedef enum logic [1:0] {A=0, B=1, C=2, D=3} fmt_e;
  function automatic int unsigned width(fmt_e f);
    unique case (f)
      A: return 8;
      B: return 16;
      C: return 32;
      D: return 64;
      default: begin
        $fatal(1, "Invalid");
      end
    endcase
  endfunction
endpackage
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  p::fmt_e f = p::A;
  logic [63:0] x, y, z;
  int unsigned w;
  always_comb w = p::width(f);
  always_comb y = x >> w;
  always_comb z = y ^ {y[31:0], y[63:32]};
  logic [63:0] acc;
  always @(posedge clk) begin
    f <= p::fmt_e'(f + 1);
    x <= {x[62:0], ~x[63]};
    acc <= acc + z;
  end
  initial begin
    x = 5;
    acc = 0;
    repeat (12) begin
      #10 $display("t=%0t f=%0d w=%0d y=%h acc=%h", $time, f, w, y, acc);
    end
    $finish;
  end
endmodule
