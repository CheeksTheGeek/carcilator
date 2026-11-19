// LRM 18.17.5: rand join, relative order kept, ratio prioritises short (0.0) or long (1.0) sequences
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
module t;
  string s;
  int seq0, seq1, seqh, i, order_ok, distinct;
  int cnt [string];
  task automatic run0(); s = ""; randsequence (TOP) TOP : rand join (0.0) S1 S2; S1 : A B; S2 : C D; A : { s = {s, "A"}; }; B : { s = {s, "B"}; }; C : { s = {s, "C"}; }; D : { s = {s, "D"}; }; endsequence endtask
  task automatic run1(); s = ""; randsequence (TOP) TOP : rand join (1.0) S1 S2; S1 : A B; S2 : C D; A : { s = {s, "A"}; }; B : { s = {s, "B"}; }; C : { s = {s, "C"}; }; D : { s = {s, "D"}; }; endsequence endtask
  task automatic runh(); s = ""; randsequence (TOP) TOP : rand join S1 S2; S1 : A B; S2 : C D; A : { s = {s, "A"}; }; B : { s = {s, "B"}; }; C : { s = {s, "C"}; }; D : { s = {s, "D"}; }; endsequence endtask
  function automatic bit ord(string x);
    int a, b, c, d;
    a = -1; b = -1; c = -1; d = -1;
    for (int k = 0; k < x.len(); k++) case (x[k]) "A": a = k; "B": b = k; "C": c = k; "D": d = k; endcase
    return x.len() == 4 && a >= 0 && b > a && c >= 0 && d > c;
  endfunction
  initial begin
    order_ok = 1;
    for (i = 0; i < 1000; i++) begin
      run0(); if (!ord(s)) order_ok = 0; if (s == "ABCD" || s == "CDAB") seq0++;
      run1(); if (!ord(s)) order_ok = 0; if (s == "ACBD" || s == "ACDB" || s == "CABD" || s == "CADB") seq1++;
      runh(); if (!ord(s)) order_ok = 0; cnt[s]++;
    end
    chk("18.17.5.rand-join-keeps-relative-order", order_ok);
    chk("18.17.5.rand-join-all-six-interleavings-default", cnt.num() == 6);
    chk("18.17.5.rand-join-ratio-0-prefers-short-sequences", seq0 > 1000 * 6 / 10);
    chk("18.17.5.rand-join-ratio-1-prefers-long-sequences", seq1 > 1000 * 6 / 10);
    $finish;
  end
endmodule
