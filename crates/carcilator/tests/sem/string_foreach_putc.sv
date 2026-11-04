// `foreach` over a string iterates the character indices (LRM 12.7.3); `s[i] = c` writes one
// character like putc (LRM 6.16: ignored for an out-of-range index or a 0 byte).
module t;
  string s;
  int n, sum;
  byte c;
  initial begin
    s = "abcd";
    n = 0; sum = 0;
    foreach (s[i]) begin n++; sum += s[i]; end
    if (n !== 4 || sum !== 97 + 98 + 99 + 100) begin $display("FAIL foreach n=%0d sum=%0d", n, sum); $stop; end
    s[1] = "X";
    if (s != "aXcd") begin $display("FAIL putc %s", s); $stop; end
    s[9] = "Z";
    if (s != "aXcd") begin $display("FAIL oob %s", s); $stop; end
    s[0] = 0;
    if (s != "aXcd") begin $display("FAIL zero %s", s); $stop; end
    c = "q";
    s[3] = c;
    if (s != "aXcq") begin $display("FAIL var %s", s); $stop; end
    s = "";
    n = 0;
    foreach (s[i]) n++;
    if (n !== 0) begin $display("FAIL empty"); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
