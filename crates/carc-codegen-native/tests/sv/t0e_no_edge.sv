// v9-t0e: no edge at time 0 for what is not a constant net: a net that follows an unwritten variable (x -> x), and a variable with an
// initialiser (6.8: initialised before any process starts, so it never changes).
module tb;
  logic never = 1'b0;
  logic v;
  wire nv = v;
  logic r = 1'b0;
  logic p = 1'b1;
  logic qn, qv, qp;
  always @(posedge never or negedge nv) if (!nv) qn <= 1'b1; else qn <= 1'b0;
  always @(posedge never or negedge r) if (!r) qv <= 1'b1; else qv <= 1'b0;
  always @(posedge p) qp <= 1'b1;
  initial begin
    #1 $display("t=1 qn=%b qv=%b qp=%b", qn, qv, qp);
    #10 $display("t=11 qn=%b qv=%b qp=%b", qn, qv, qp);
    $finish;
  end
endmodule
