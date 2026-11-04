// process::srandom / get_randstate / set_randstate (IEEE 1800-2023 18.13.3-18.13.5, 18.14.2):
// reseeding and restoring the state replays the $urandom stream of the process.
module t;
  process p;
  string s;
  int a, b, c, d;
  initial begin
    p = process::self();
    p.srandom(3);
    a = $urandom;
    p.srandom(3);
    b = $urandom;
    if (a !== b) begin $display("FAIL srandom %0d %0d", a, b); $stop; end
    p.srandom(4);
    c = $urandom;
    if (c === a) begin $display("FAIL other seed"); $stop; end
    s = p.get_randstate();
    a = $urandom;
    b = $urandom;
    p.set_randstate(s);
    c = $urandom;
    d = $urandom;
    if (a !== c || b !== d) begin $display("FAIL restore"); $stop; end
    $display("PASS");
    $finish;
  end
endmodule
