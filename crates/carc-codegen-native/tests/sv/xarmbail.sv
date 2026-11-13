// An X constant inside an arm of a case or an if (`default: q = 'x`) does not take the unit's fast body away: a run with known inputs that
// takes another arm uses it, the run that reaches the X arm hands over to the four-state body (lane v9-opdhry). A never-written X variable
// `xs` is read in the cycles with n % 7 == 5 only, so the unit has both bodies; `sel` reaches the default arm in some cycles.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  integer n = 0;
  logic [7:0] xs;            // never written: X for the whole run
  logic [2:0] sel = 0;
  logic [3:0] a = 0;
  logic [3:0] q1, q2;
  logic [7:0] q3;
  always_comb begin
    case (sel)
      3'd0: q1 = a;
      3'd1: q1 = ~a;
      3'd2: q1 = a + 4'd3;
      3'd3: q1 = (n % 7 == 5) ? xs[3:0] : a;
      default: q1 = 4'bxxxx;
    endcase
  end
  always_comb begin
    if (sel == 3'd5) q2 = 4'bx1x0;
    else if (sel == 3'd6) q2 = 4'bzzzz;
    else q2 = a ^ {1'b0, sel};
  end
  always_comb begin
    q3 = 8'd0;
    case (sel[1:0])
      2'd0: q3 = {a, a};
      2'd1: q3 = 8'bxxxx0000;
      2'd2: q3 = ((n % 7 == 5) ? xs : 8'd1) + {4'd0, a};
      default: q3 = 8'hff;
    endcase
  end
  always @(posedge clk) begin
    n <= n + 1;
    sel <= (n % 8) ^ ((n / 8) % 8);
    a <= n % 16;
  end
  integer k = 0;
  always @(negedge clk) begin
    $display("%0d sel=%0d a=%0d q1=%b q2=%b q3=%b", n, sel, a, q1, q2, q3);
    k = k + 1;
    if (k == 80) $finish;
  end
endmodule
