// v9-t0e: a net that settles to a constant at time 0 delivers the edge of Table 9-2 (z/x -> const) to every event control armed on it
// (LRM 6.6 net default z, 4.9.1 time-0 continuous-assignment update, 4.7 unordered start, 9.4.2 Table 9-2). Reset value 1 so that "edge",
// "no edge" (x) and two-state (0) are three different outputs.
module and2(input a1, input a2, output z); assign z = a1 & a2; endmodule
module src0(output y); assign y = 1'b0; endmodule
module src1(output y); assign y = 1'b1; endmodule
module tb;
  logic never = 1'b0;
  wire r_assign; assign r_assign = 1'b0;
  wire r_decl = 1'b0;
  wire r_gate; and g(r_gate, 1'b0, 1'b1);
  wire s0, s1, r_cell; src0 u0(.y(s0)); src1 u1(.y(s1)); and2 ua(.a1(s0), .a2(s1), .z(r_cell));
  wire p_assign = 1'b1;
  wire p_gate; or og(p_gate, 1'b1, 1'b0);
  logic qa, qd, qg, qc, pa, pg, pn, nq;
  always @(posedge never or negedge r_assign) if (!r_assign) qa <= 1'b1; else qa <= 1'b0;
  always @(posedge never or negedge r_decl) if (!r_decl) qd <= 1'b1; else qd <= 1'b0;
  always @(posedge never or negedge r_gate) if (!r_gate) qg <= 1'b1; else qg <= 1'b0;
  always @(posedge never or negedge r_cell) if (!r_cell) qc <= 1'b1; else qc <= 1'b0;
  always @(posedge p_assign) pa <= 1'b1;   // z -> 1 is a posedge
  always @(posedge p_gate) pg <= 1'b1;     // x -> 1 is a posedge
  always @(posedge r_assign) pn <= 1'b1;   // z -> 0 is no posedge
  always @(negedge p_assign) nq <= 1'b1;   // z -> 1 is no negedge
  initial begin
    #1 $display("t=1 qa=%b qd=%b qg=%b qc=%b pa=%b pg=%b pn=%b nq=%b", qa, qd, qg, qc, pa, pg, pn, nq);
    #10 $display("t=11 qa=%b qd=%b qg=%b qc=%b pa=%b pg=%b pn=%b nq=%b", qa, qd, qg, qc, pa, pg, pn, nq);
    $finish;
  end
endmodule
