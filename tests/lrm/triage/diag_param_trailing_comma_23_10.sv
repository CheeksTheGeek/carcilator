// LRM 23.10 (A.4.1.1 list_of_parameter_value_assignments): a trailing comma in a parameter value list is a syntax error.
// Expected: the compiler REJECTS this file. The golden is the single line produced when it is (wrongly) accepted and run:
// "FAIL 23.10-trailing-comma-accepted".
module sub #(parameter P = 1) (); endmodule
module t;
  sub #(.P(13),) u ();
  initial begin
    $display("FAIL 23.10-trailing-comma-accepted");
    $finish;
  end
endmodule
