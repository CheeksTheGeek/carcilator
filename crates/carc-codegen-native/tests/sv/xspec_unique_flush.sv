// A `unique case` in an always_comb whose selector is X when the process first runs: the pending
// no-match report is flushed when the process re-runs in the same time step (LRM 12.5.3.1), also
// when the re-run takes the fast (all bits known) body of the dual cluster: no report at all.
module top;
  logic [3:0] a;
  logic [7:0] r;
  always_comb begin
    r = 8'h0;
    unique case (a)
      4'd1: r = 8'h11;
      4'd2: r = 8'h22;
    endcase
  end
  initial a <= 4'd1;
  initial begin
    #5 $display("r=%h", r);
    $finish;
  end
endmodule
