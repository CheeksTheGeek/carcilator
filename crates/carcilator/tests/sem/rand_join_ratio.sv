// LRM 18.17.5: rand join (0.0) prefers the shorter remaining sequence (A B C D / C D A B), (1.0) the longer.
module t;
  string s;
  int seq0, seq1, i;
  task automatic run(input real w);
    s = "";
    if (w == 0.0) randsequence (TOP) TOP : rand join (0.0) S1 S2; S1 : A B; S2 : C D; A : { s = {s, "A"}; }; B : { s = {s, "B"}; }; C : { s = {s, "C"}; }; D : { s = {s, "D"}; }; endsequence
    else randsequence (TOP) TOP : rand join (1.0) S1 S2; S1 : A B; S2 : C D; A : { s = {s, "A"}; }; B : { s = {s, "B"}; }; C : { s = {s, "C"}; }; D : { s = {s, "D"}; }; endsequence
  endtask
  initial begin
    for (i = 0; i < 600; i++) begin
      run(0.0); if (s == "ABCD" || s == "CDAB") seq0++;
      run(1.0); if (s == "ACBD" || s == "ACDB" || s == "CABD" || s == "CADB") seq1++;
    end
    if (seq0 > 600 * 6 / 10 && seq1 > 600 * 6 / 10) $display("PASS"); else $display("FAIL %0d %0d", seq0, seq1);
    $finish;
  end
endmodule
