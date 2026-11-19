//@rule 3.4-program-ends-sim
program r_3_4_program_ends_sim;
  initial #5;
  final $display("%s 3.4-program-ends-sim", ($time == 5) ? "PASS" : "FAIL");
endprogram
